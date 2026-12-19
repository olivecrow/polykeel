use crate::Result;
use polykeel_core::{Aabb3, DMat4, DQuat, DVec3, DiagnosticCode, PolykeelError::InvalidGeometry};
use polykeel_spatial::{
    AssemblyKey, ClosestPair, PlacedPart, SceneAssembly, expanded, overlaps, transform_bounds,
};

#[derive(Debug, Clone)]
pub struct DoorSweep {
    pub door: AssemblyKey,
    pub pivot: DVec3,
    pub axis: DVec3,
    pub range_deg: [f64; 2],
    pub obstacles: Vec<AssemblyKey>,
    pub clearance: f64,
    pub tolerance: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum ClearanceShape<'a> {
    /// Endpoints relative to the path position.
    Capsule {
        start: DVec3,
        end: DVec3,
        radius: f64,
    },
    /// Translate the part's world pose by the path offsets.
    Volume(&'a PlacedPart),
}

#[derive(Debug, Clone)]
pub struct SweepViolation {
    pub code: DiagnosticCode,
    pub obstacle: AssemblyKey,
    /// Signed degrees for a door, path arc length in metres for clearance.
    pub range: [f64; 2],
    pub at: f64,
    pub min_clearance: f64,
    pub required: f64,
    pub witness: ClosestPair,
    /// No colliding pose was found, but the remaining interval cannot be certified safe.
    pub uncertain: bool,
}

fn validate(clearance: f64, tolerance: f64) -> Result<()> {
    if !clearance.is_finite() || clearance < 0. || !tolerance.is_finite() || tolerance <= 0. {
        return Err(InvalidGeometry("invalid clearance or sweep tolerance"));
    }
    Ok(())
}

fn closed(p: &PlacedPart) -> bool {
    p.mesh
        .check_manifold_stats()
        .is_ok_and(|s| s.is_closed_manifold())
}

fn volume_pair(
    moving: &PlacedPart,
    m: DMat4,
    obstacle: &PlacedPart,
    solid: [bool; 2],
) -> ClosestPair {
    let b = obstacle.matrix();
    let mut pair = moving.blas.closest_pair(&obstacle.blas, m, b).unwrap();
    if pair.distance() > 1e-10
        && overlaps(
            transform_bounds(moving.blas.bounds().unwrap(), m),
            obstacle.world_aabb,
        )
    {
        // A component completely within a solid has zero clearance even without surface hits.
        for (test, inner, outer, relative, world) in [
            (solid[1], moving, obstacle, b.inverse() * m, m),
            (solid[0], obstacle, moving, m.inverse() * b, b),
        ] {
            if test
                && let Some(v) = inner
                    .mesh
                    .indices
                    .iter()
                    .map(|tri| inner.mesh.positions[tri[0] as usize])
                    .find(|&p| {
                        outer
                            .blas
                            .contains_point(relative.transform_point3(p), 1e-10)
                    })
            {
                let p = world.transform_point3(v);
                pair = ClosestPair {
                    first: p,
                    second: p,
                };
                break;
            }
        }
    }
    pair
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at: f64,
    pair: ClosestPair,
    distance: f64,
}

fn append(out: &mut Vec<SweepViolation>, next: SweepViolation) {
    if let Some(last) = out.last_mut()
        && last.obstacle == next.obstacle
        && last.range[1] == next.range[0]
    {
        last.range[1] = next.range[1];
        last.uncertain &= next.uncertain;
        if next.min_clearance < last.min_clearance {
            last.at = next.at;
            last.min_clearance = next.min_clearance;
            last.witness = next.witness;
        }
    } else {
        out.push(next);
    }
}

struct Sweep<'a> {
    obstacle: &'a AssemblyKey,
    required: f64,
    tolerance: f64,
    code: DiagnosticCode,
}
impl Sweep<'_> {
    /// Speed bounds the motion of every surface point per parameter unit.
    fn trace(
        &self,
        range: [f64; 2],
        speed: f64,
        sample: impl Fn(f64) -> Sample,
        out: &mut Vec<SweepViolation>,
    ) {
        let [start, end] = range;
        let mut stack = vec![(sample(start), sample(end))];
        while let Some((a, b)) = stack.pop() {
            let mid = sample(a.at.midpoint(b.at));
            let motion = (b.at - a.at).abs() * speed;
            let margin = mid.distance - self.required;
            if margin > motion * 0.5 {
                continue;
            }
            let best = [mid, a, b]
                .into_iter()
                .min_by(|x, y| x.distance.total_cmp(&y.distance))
                .unwrap();
            let hit = best.distance < self.required || best.distance <= 1e-10;
            // The entire interval is blocked if even the upper distance bound fails.
            // Near a boundary refine a miss further, preserving any unproved sliver.
            let terminal = motion <= self.tolerance && (hit || motion <= self.tolerance / 64.);
            if margin + motion * 0.5 < 0. || terminal || mid.at == a.at || mid.at == b.at {
                if motion == 0. && !hit {
                    continue;
                }
                append(
                    out,
                    SweepViolation {
                        code: self.code,
                        obstacle: self.obstacle.clone(),
                        range: [a.at, b.at],
                        at: best.at,
                        min_clearance: best.distance.max(0.),
                        required: self.required,
                        witness: best.pair,
                        uncertain: !hit,
                    },
                );
            } else {
                stack.push((mid, b));
                stack.push((a, mid));
            }
        }
    }
}

pub fn check_door_sweep(scene: &SceneAssembly, check: &DoorSweep) -> Result<Vec<SweepViolation>> {
    validate(check.clearance, check.tolerance)?;
    let door = scene
        .parts
        .get(&check.door)
        .ok_or(InvalidGeometry("missing door"))?;
    let axis = check
        .axis
        .try_normalize()
        .ok_or(InvalidGeometry("invalid hinge axis"))?;
    if !check.pivot.is_finite() || !check.range_deg.iter().all(|v| v.is_finite()) {
        return Err(InvalidGeometry("invalid door pose"));
    }
    let mut radius = 0.0_f64;
    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in door.world_vertices() {
        let d = v - check.pivot;
        let h = d.dot(axis);
        low = low.min(h);
        high = high.max(h);
        radius = radius.max((d - axis * h).length());
    }
    let centerline = [check.pivot + axis * low, check.pivot + axis * high];
    let bounds = expanded(
        Aabb3::from_points(&centerline).unwrap(),
        radius + check.clearance,
    );
    let mut out = Vec::new();
    let base = DMat4::from_translation(-check.pivot) * door.matrix();
    let is_closed = closed(door);
    for key in scene.tlas.query_aabb_instances(bounds) {
        if key == check.door || !check.obstacles.contains(&key) {
            continue;
        }
        let obstacle = &scene.parts[&key];
        let solid = [is_closed, closed(obstacle)];
        let sweep = Sweep {
            obstacle: &key,
            required: check.clearance,
            tolerance: check.tolerance,
            code: DiagnosticCode::SweepBlocked,
        };
        sweep.trace(
            check.range_deg,
            radius * std::f64::consts::PI / 180.,
            |at| {
                let q = DQuat::from_axis_angle(axis, at.to_radians());
                let m = DMat4::from_rotation_translation(q, check.pivot) * base;
                let pair = volume_pair(door, m, obstacle, solid);
                Sample {
                    at,
                    pair,
                    distance: pair.distance(),
                }
            },
            &mut out,
        );
    }
    let sign = (check.range_deg[1] - check.range_deg[0]).signum();
    out.sort_by(|a, b| (a.range[0] * sign).total_cmp(&(b.range[0] * sign)));
    Ok(out)
}

/// Sweep a capsule or a fixed-orientation volume over a polyline, including a
/// single stationary pose. The radius is subtracted exactly once.
pub fn check_clearance(
    scene: &SceneAssembly,
    shape: ClearanceShape<'_>,
    path: &[DVec3],
    obstacles: &[AssemblyKey],
    clearance: f64,
    tolerance: f64,
) -> Result<Vec<SweepViolation>> {
    validate(clearance, tolerance)?;
    let path_bounds =
        Aabb3::from_points(path).ok_or(InvalidGeometry("empty or invalid clearance path"))?;
    let (local, solid) = match shape {
        ClearanceShape::Volume(p) => (p.world_aabb, closed(p)),
        ClearanceShape::Capsule { start, end, radius } => {
            if !radius.is_finite() || radius < 0. {
                return Err(InvalidGeometry("invalid capsule radius"));
            }
            (
                expanded(
                    Aabb3::from_points(&[start, end]).ok_or(InvalidGeometry("invalid capsule"))?,
                    radius,
                ),
                false,
            )
        }
    };
    let bounds = expanded(
        Aabb3 {
            min: path_bounds.min + local.min,
            max: path_bounds.max + local.max,
        },
        clearance,
    );
    let mut out = Vec::new();
    for key in scene.tlas.query_aabb_instances(bounds) {
        if !obstacles.contains(&key) || matches!(shape, ClearanceShape::Volume(p) if p.key == key) {
            continue;
        }
        let obstacle = &scene.parts[&key];
        let is_closed = closed(obstacle);
        let m = obstacle.matrix();
        let sweep = Sweep {
            obstacle: &key,
            required: clearance,
            tolerance,
            code: DiagnosticCode::ClearanceBlocked,
        };
        let mut distance = 0.;
        for i in 0..(path.len() - 1).max(1) {
            let a = path[i];
            let b = path.get(i + 1).copied().unwrap_or(a);
            let len = a.distance(b);
            sweep.trace(
                [distance, distance + len],
                1.,
                |at| {
                    let pos = if len > 0. {
                        a.lerp(b, (at - distance) / len)
                    } else {
                        a
                    };
                    match shape {
                        ClearanceShape::Volume(p) => {
                            let pair = volume_pair(
                                p,
                                DMat4::from_translation(pos) * p.matrix(),
                                obstacle,
                                [solid, is_closed],
                            );
                            Sample {
                                at,
                                pair,
                                distance: pair.distance(),
                            }
                        }
                        ClearanceShape::Capsule { start, end, radius } => {
                            let mut pair = obstacle
                                .blas
                                .closest_segment(pos + start, pos + end, m)
                                .unwrap();
                            let mut distance = pair.distance();
                            if is_closed
                                && distance > 0.
                                && obstacle.blas.contains_point(
                                    m.inverse().transform_point3(pos + start),
                                    1e-10,
                                )
                            {
                                pair = ClosestPair {
                                    first: pos + start,
                                    second: pos + start,
                                };
                                distance = 0.;
                            }
                            pair.first += (pair.second - pair.first).normalize_or_zero()
                                * radius.min(distance);
                            Sample {
                                at,
                                pair,
                                distance: distance - radius,
                            }
                        }
                    }
                },
                &mut out,
            );
            distance += len;
        }
    }
    out.sort_by(|a, b| a.range[0].total_cmp(&b.range[0]));
    Ok(out)
}
