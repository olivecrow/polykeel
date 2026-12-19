use crate::{Result, planar::*};
use polykeel_core::{DVec3, DiagnosticCode, PolykeelError::InvalidGeometry};
use polykeel_spatial::{
    AssemblyKey, PlacedPart, SceneAssembly, clip_polygon, footprint_overlap, support_faces,
    triangle_normal,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct Penetration {
    pub code: DiagnosticCode,
    pub parts: [AssemblyKey; 2],
    pub witness: DVec3,
    pub containment: bool,
}

fn interior_witness(inner: &PlacedPart, outer: &PlacedPart, inner_closed: bool) -> Option<DVec3> {
    let inv = outer.matrix().inverse();
    let inside = |p: DVec3| outer.blas.contains_point(inv.transform_point3(p), 1e-9);
    // Include coincident shells and edge-aligned intersections, but not surface contact.
    let step = inner.world_aabb.diagonal().min(outer.world_aabb.diagonal()) * 1e-7;
    let inner_inv = inner.matrix().inverse();
    for tri in inner.triangles() {
        let [a, b, c] = tri;
        let center = (a + b + c) / 3.;
        if let Some(p) = [a, b, c, center].into_iter().find(|&v| inside(v)) {
            return Some(p);
        }
        let p = center - triangle_normal(tri) * step;
        if inner_closed
            && inside(p)
            && inner
                .blas
                .contains_point(inner_inv.transform_point3(p), 1e-9)
        {
            return Some(p);
        }
    }
    None
}

pub fn check_penetration(
    scene: &SceneAssembly,
    allowed: &[(AssemblyKey, AssemblyKey)],
) -> Vec<Penetration> {
    let mut issues = Vec::new();
    let mut closed = BTreeMap::new();
    let mut is_solid = |p: &PlacedPart| {
        *closed
            .entry(std::sync::Arc::as_ptr(&p.blas))
            .or_insert_with(|| {
                p.mesh
                    .check_manifold_stats()
                    .is_ok_and(|s| s.is_closed_manifold())
            })
    };
    for (ka, kb) in scene.tlas.query_overlapping_pairs() {
        if allowed
            .iter()
            .any(|(x, y)| (x == &ka && y == &kb) || (x == &kb && y == &ka))
        {
            continue;
        }
        let (a, b) = (&scene.parts[&ka], &scene.parts[&kb]);
        let bounds = a.world_aabb;
        let other = b.world_aabb;
        // A zero-thickness sheet can cut through another surface. Reject only
        // separating axes and tangencies at opposite ends of the two bounds.
        if (bounds.max - other.min)
            .min(other.max - bounds.min)
            .min_element()
            <= 1e-10
        {
            continue;
        }
        let crossing = a.blas.first_crossing(&b.blas, a.matrix(), b.matrix());
        if let Some(witness) = crossing.or_else(|| {
            let (ca, cb) = (is_solid(a), is_solid(b));
            if cb && let Some(p) = interior_witness(a, b, ca) {
                return Some(p);
            }
            if ca { interior_witness(b, a, cb) } else { None }
        }) {
            issues.push(Penetration {
                code: DiagnosticCode::Penetration,
                parts: [ka, kb],
                witness,
                containment: crossing.is_none(),
            });
        }
    }
    issues
}

#[derive(Clone, Debug)]
pub struct SupportReport {
    pub code: Option<DiagnosticCode>,
    pub part: AssemblyKey,
    pub supports: BTreeSet<AssemblyKey>,
    pub touching: BTreeSet<AssemblyKey>,
    pub footprint_area: f64,
    pub contact_area: f64,
    /// None when there is no measurable footprint.
    pub area_ratio: Option<f64>,
    pub gap_range: Option<[f64; 2]>,
    pub max_gap: f64,
    pub min_area_ratio: f64,
    pub previous_ratio: Option<f64>,
}

/// Aggregate all declared supports for this occurrence. Supply the last committed
/// report to distinguish regression from an initially unsupported placement.
pub fn check_support(
    scene: &SceneAssembly,
    part: &AssemblyKey,
    max_gap: f64,
    min_area_ratio: f64,
    previous: Option<&SupportReport>,
) -> Result<SupportReport> {
    if !max_gap.is_finite() || max_gap < 0. || !(0.0..=1.).contains(&min_area_ratio) {
        return Err(InvalidGeometry("invalid support policy"));
    }
    let source = scene
        .parts
        .get(part)
        .ok_or(InvalidGeometry("unknown supported part"))?;
    let supports = scene
        .relations
        .supports
        .get(part)
        .cloned()
        .unwrap_or_default();
    let bottom = source
        .triangles()
        .flatten()
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let (mut footprint, mut contacts) = (Vec::new(), Vec::new());
    let mut touching = BTreeSet::new();
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for face in source
        .triangles()
        .filter(|&tri| triangle_normal(tri).y < -1e-9)
    {
        let lower = clip_polygon(&face, |p| bottom + max_gap - p.y + 1e-12);
        if lower.len() < 3 {
            continue;
        }
        push_xz(&mut footprint, &lower);
        for key in &supports {
            let Some(support) = scene.parts.get(key) else {
                continue;
            };
            for upper in support_faces(&lower, support) {
                let patch = footprint_overlap(&lower, upper);
                if patch.len() < 3 {
                    continue;
                }
                let n = triangle_normal(upper);
                let gap = |p: DVec3| n.dot(p - upper[0]) / n.y;
                for &p in &patch {
                    low = low.min(gap(p));
                    high = high.max(gap(p));
                }
                let patch = clip_polygon(&patch, |p| gap(p) + 1e-12);
                let patch = clip_polygon(&patch, |p| max_gap - gap(p) + 1e-12);
                let before = contacts.len();
                push_xz(&mut contacts, &patch);
                if contacts.len() > before {
                    touching.insert(key.clone());
                }
            }
        }
    }
    let footprint_area = area(&union(&footprint));
    let contact_area = area(&union(&contacts)).min(footprint_area);
    let area_ratio = (footprint_area > 0.).then(|| contact_area / footprint_area);
    let previous = previous.filter(|p| {
        &p.part == part
            && p.supports == supports
            && p.max_gap == max_gap
            && p.min_area_ratio == min_area_ratio
    });
    let code = if contact_area > 0. && area_ratio.is_some_and(|r| r + 1e-12 >= min_area_ratio) {
        None
    } else if previous.is_some_and(|p| p.code.is_none()) {
        Some(DiagnosticCode::SupportLost)
    } else {
        Some(DiagnosticCode::Floating)
    };
    Ok(SupportReport {
        code,
        part: part.clone(),
        supports,
        touching,
        footprint_area,
        contact_area,
        area_ratio,
        gap_range: (low <= high).then_some([low, high]),
        max_gap,
        min_area_ratio,
        previous_ratio: previous.and_then(|p| p.area_ratio),
    })
}
