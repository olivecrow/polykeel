use crate::{
    AssemblyKey, PlacedPart, Result, SceneAssembly, Triangle, transform_bounds, triangle_normal,
};
use glam::DMat3;
use polykeel_core::{Aabb3, AnchorId, DQuat, DVec3, DiagnosticCode, PolykeelError};
use polykeel_mesh::AnchorPose;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone)]
pub struct AnchorRef {
    pub part: AssemblyKey,
    /// None selects the local origin.
    pub anchor: Option<AnchorId>,
}
impl From<AssemblyKey> for AnchorRef {
    fn from(part: AssemblyKey) -> Self {
        Self { part, anchor: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttachAlign {
    Position,
    Frame,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportMode {
    Solve,
    Validate,
}

#[derive(Debug, Clone)]
pub struct Placement {
    pub part: AssemblyKey,
    pub kind: PlacementKind,
}

#[derive(Debug, Clone)]
pub enum PlacementKind {
    Attach {
        source: AnchorId,
        target: AnchorRef,
        align: AttachAlign,
    },
    OnTopOf {
        support: AssemblyKey,
        gap: f64,
    },
    OffsetFrom {
        source: Option<AnchorId>,
        target: AnchorRef,
        offset: DVec3,
    },
    Align {
        source: Option<AnchorId>,
        target: AnchorRef,
        axis: DVec3,
    },
    Between {
        start: AnchorRef,
        end: AnchorRef,
        t: f64,
    },
    LookAt {
        target: AnchorRef,
        up_hint: DVec3,
    },
    /// Targets are the resolved selector candidates.
    SnapToSurface {
        targets: Vec<AssemblyKey>,
        direction: DVec3,
        max_distance: f64,
    },
    SupportedBy {
        support: AssemblyKey,
        mode: SupportMode,
    },
}
use PlacementKind::*;

fn unresolved(message: impl Into<String>) -> PolykeelError {
    PolykeelError::Diagnostic {
        code: DiagnosticCode::AttachmentUnresolved,
        message: message.into(),
    }
}

fn frame(y: DVec3, z: DVec3) -> Result<DQuat> {
    let y = y
        .try_normalize()
        .ok_or_else(|| unresolved("zero anchor axis"))?;
    let x = y
        .cross(z)
        .try_normalize()
        .ok_or_else(|| unresolved("degenerate frame"))?;
    Ok(DQuat::from_mat3(&DMat3::from_cols(x, y, x.cross(y))).normalize())
}
fn anchor_frame(p: &AnchorPose) -> Result<DQuat> {
    if !p.position.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    if let Some(q) = p.frame {
        if !q.is_normalized()
            || p.axis
                .is_some_and(|a| a.normalize_or_zero().distance(q * DVec3::Y) > 1e-6)
        {
            return Err(unresolved("invalid anchor frame or axis mismatch"));
        }
        return Ok(q);
    }
    match p.axis {
        Some(y) => frame(y, DVec3::Z).or_else(|_| frame(y, DVec3::X)),
        None => Ok(DQuat::IDENTITY),
    }
}
impl PlacedPart {
    pub fn world_anchor(&self, id: Option<&AnchorId>) -> Result<(DVec3, DQuat)> {
        let t = self.transform;
        let Some(id) = id else {
            return Ok((t.translation, t.rotation));
        };
        let pose = self
            .anchors
            .get(id)
            .ok_or_else(|| unresolved(format!("missing anchor {:?}.{id}", self.key)))?;
        let q = anchor_frame(pose)?;
        let m = t.matrix()?;
        Ok((
            m.transform_point3(pose.position),
            frame(
                m.transform_vector3(q * DVec3::Y),
                m.transform_vector3(q * DVec3::Z),
            )?,
        ))
    }
}

/// Clip points on a triangle against a linear half-space, keeping nonnegative values.
pub fn clip_polygon(points: &[DVec3], distance: impl Fn(DVec3) -> f64) -> Vec<DVec3> {
    let mut out = Vec::with_capacity(points.len() + 1);
    let Some(mut prev) = points.last().copied() else {
        return out;
    };
    let mut d = distance(prev);
    for &p in points {
        let h = distance(p);
        if (d < 0.) != (h < 0.) {
            out.push(prev.lerp(p, d / (d - h)));
        }
        if h >= 0. {
            out.push(p);
        }
        prev = p;
        d = h;
    }
    out
}

/// Project onto an upward-facing support. The polygon retains the lower face's heights.
pub fn footprint_overlap(lower: &[DVec3], upper: Triangle) -> Vec<DVec3> {
    let mut points = lower.to_vec();
    for i in 0..3 {
        let a = upper[i];
        let edge = upper[(i + 1) % 3] - a;
        points = clip_polygon(&points, |p| edge.cross(p - a).y);
    }
    points
}

pub fn support_faces<'a>(
    lower: &[DVec3],
    support: &'a PlacedPart,
) -> impl Iterator<Item = Triangle> + 'a {
    Aabb3::from_points(lower)
        .into_iter()
        .flat_map(|mut column| {
            column.min.y = support.world_aabb.min.y;
            column.max.y = support.world_aabb.max.y;
            let b = transform_bounds(column, support.matrix().inverse());
            support.blas.query_aabb(b)
        })
        .map(|i| support.world_triangle(i))
        .filter(|&t| triangle_normal(t).y > 1e-9)
}

fn on_top(part: &PlacedPart, support: &PlacedPart, gap: f64) -> Result<f64> {
    let mut rise = f64::NEG_INFINITY;
    for lower in part
        .triangles()
        .filter(|&tri| triangle_normal(tri).y < -1e-9)
    {
        for upper in support_faces(&lower, support) {
            let points = footprint_overlap(&lower, upper);
            let n = triangle_normal(upper);
            if points
                .windows(3)
                .any(|v| (v[1] - v[0]).cross(v[2] - v[0]).y.abs() > 1e-15)
            {
                for p in points {
                    rise = rise.max(n.dot(upper[0] - p) / n.y);
                }
            }
        }
    }
    if !rise.is_finite() {
        return Err(unresolved(format!(
            "no supporting footprint for {:?}",
            part.key
        )));
    }
    Ok(part.transform.translation.y + rise + gap)
}

fn look_at(delta: DVec3, up: DVec3) -> Result<DQuat> {
    let z = delta
        .try_normalize()
        .ok_or_else(|| unresolved("coincident look_at target"))?;
    let up = if up.cross(z).length_squared() < 1e-18 {
        [DVec3::X, DVec3::Y, DVec3::Z]
            .into_iter()
            .min_by(|a, b| a.dot(z).abs().total_cmp(&b.dot(z).abs()))
            .unwrap()
    } else {
        up
    };
    frame(z.cross(up.cross(z)), z)
}

// Incremental orthogonal projection solves dot(axis, translation) = distance
// while retaining the input translation in unconstrained directions.
fn constrain(p: &mut DVec3, basis: &mut Vec<DVec3>, axis: DVec3, distance: f64) -> Result<()> {
    if !axis.is_finite() || !distance.is_finite() {
        return Err(PolykeelError::NonFinite);
    }
    let mut v = axis;
    for &u in basis.iter() {
        v -= u * v.dot(u);
    }
    let residual = distance - axis.dot(*p);
    if v.length_squared() > 1e-20 {
        *p += v * (residual / v.length_squared());
        basis.push(v.normalize());
    } else if residual.abs() > 1e-6 {
        return Err(unresolved(format!(
            "conflicting placement on {axis}, residual {residual} m"
        )));
    }
    Ok(())
}

fn solve_part(
    scene: &SceneAssembly,
    key: &AssemblyKey,
    rules: &[&PlacementKind],
) -> Result<polykeel_core::Transform3> {
    let target = |r: &AnchorRef| scene.parts[&r.part].world_anchor(r.anchor.as_ref());
    let initial = &scene.parts[key];
    let mut part = initial.clone();
    // Look-at reads the solved pivot. Re-evaluate after translation, and verify stability.
    for pass in 0..8 {
        let mut rotation: Option<DQuat> = None;
        let mut deferred_look = false;
        for &rule in rules {
            let q = match rule {
                Attach {
                    source,
                    target: r,
                    align: AttachAlign::Frame,
                } => {
                    target(r)?.1
                        * initial.world_anchor(Some(source))?.1.inverse()
                        * initial.transform.rotation
                }
                LookAt { target: r, up_hint } => {
                    let delta = target(r)?.0 - part.transform.translation;
                    if pass == 0 && delta == DVec3::ZERO {
                        // A simultaneous position constraint can separate the pivots.
                        deferred_look = true;
                        continue;
                    }
                    look_at(delta, *up_hint)?
                }
                _ => continue,
            }
            .normalize();
            if rotation.is_some_and(|prev| prev.dot(q).abs() < 1. - 1e-12) {
                return Err(unresolved("conflicting rotation constraints"));
            }
            rotation = Some(q);
        }
        if let Some(q) = rotation {
            part.transform.rotation = q;
        }
        let mut p = initial.transform.translation;
        let mut basis = Vec::new();
        let local = |id| {
            part.world_anchor(id)
                .map(|(v, _)| v - part.transform.translation)
        };
        for &rule in rules {
            let goal = match rule {
                Attach {
                    source, target: r, ..
                } => target(r)?.0 - local(Some(source))?,
                OffsetFrom {
                    source,
                    target: r,
                    offset,
                } => {
                    let (pos, q) = target(r)?;
                    pos + q * (*offset) - local(source.as_ref())?
                }
                Align {
                    source,
                    target: r,
                    axis,
                } => {
                    let a = axis
                        .try_normalize()
                        .ok_or_else(|| unresolved("invalid alignment axis"))?;
                    constrain(
                        &mut p,
                        &mut basis,
                        a,
                        a.dot(target(r)?.0 - local(source.as_ref())?),
                    )?;
                    continue;
                }
                Between { start, end, t } => {
                    if !(0.0..=1.).contains(t) {
                        return Err(unresolved("between t outside [0,1]"));
                    }
                    target(start)?.0.lerp(target(end)?.0, *t)
                }
                SnapToSurface {
                    targets,
                    direction,
                    max_distance,
                } => {
                    let cast = |skip: Option<&AssemblyKey>| {
                        scene.tlas.raycast_filtered(
                            initial.transform.translation,
                            *direction,
                            *max_distance,
                            |id| id != key && Some(id) != skip && targets.contains(id),
                        )
                    };
                    let hit = cast(None)
                        .ok_or_else(|| unresolved(format!("snap_to_surface missed for {key:?}")))?;
                    if cast(Some(&hit.key))
                        .is_some_and(|h| h.hit.distance <= hit.hit.distance + 1e-9)
                    {
                        return Err(unresolved("ambiguous snap_to_surface hit"));
                    }
                    hit.hit.position
                }
                _ => continue,
            };
            for a in [DVec3::X, DVec3::Y, DVec3::Z] {
                constrain(&mut p, &mut basis, a, goal.dot(a))?;
            }
        }
        let previous = part.transform.translation;
        part.transform.translation = p;
        for &rule in rules {
            let (support, gap) = match rule {
                OnTopOf { support, gap } => (support, *gap),
                SupportedBy {
                    support,
                    mode: SupportMode::Solve,
                } => (support, 0.),
                _ => continue,
            };
            let y = on_top(&part, &scene.parts[support], gap)?;
            constrain(&mut p, &mut basis, DVec3::Y, y)?;
        }
        part.transform.translation = p;
        if !deferred_look
            && (p.distance(previous) < 1e-9 || !rules.iter().any(|r| matches!(r, LookAt { .. })))
        {
            return Ok(part.transform);
        }
    }
    Err(unresolved(format!(
        "placement did not converge for {key:?}"
    )))
}

/// Validate local geometry and anchors, then solve world transforms in stable DAG order.
/// Validation-only supports are retained for lint without moving either part.
pub fn solve_placements(
    parts: impl IntoIterator<Item = PlacedPart>,
    placements: &[Placement],
) -> Result<SceneAssembly> {
    let mut scene = SceneAssembly::new(parts)?;
    let mut inputs = BTreeMap::new();
    let mut rules = BTreeMap::<_, Vec<_>>::new();
    for p in scene.parts.values() {
        for a in p.anchors.values() {
            anchor_frame(a)?;
        }
        inputs.insert(p.key.clone(), BTreeSet::new());
    }
    for (index, Placement { part, kind }) in placements.iter().enumerate() {
        let deps = inputs
            .get_mut(part)
            .ok_or_else(|| unresolved(format!("placement {index}: missing part {part:?}")))?;
        let targets = match kind {
            Attach { target, .. }
            | OffsetFrom { target, .. }
            | Align { target, .. }
            | LookAt { target, .. } => vec![&target.part],
            OnTopOf { support, .. } => vec![support],
            Between { start, end, .. } => vec![&start.part, &end.part],
            SnapToSurface { targets, .. } => targets.iter().filter(|&k| k != part).collect(),
            SupportedBy { support, mode } => {
                scene.relations.add_support(part, support);
                if *mode == SupportMode::Validate {
                    if !scene.parts.contains_key(support) {
                        return Err(unresolved(format!(
                            "placement {index}: missing support {support:?}"
                        )));
                    }
                    continue;
                }
                vec![support]
            }
        };
        for key in targets {
            if !scene.parts.contains_key(key) {
                return Err(unresolved(format!(
                    "placement {index}: missing target {key:?}"
                )));
            }
            deps.insert(key.clone());
            scene
                .relations
                .dependents
                .entry(key.clone())
                .or_default()
                .insert(part.clone());
        }
        rules.entry(part.clone()).or_default().push(kind);
    }
    let mut ready: BTreeSet<_> = inputs
        .iter()
        .filter(|(_, deps)| deps.is_empty())
        .map(|(k, _)| k.clone())
        .collect();
    while let Some(key) = ready.pop_first() {
        if let Some(steps) = rules.get(&key) {
            let transform = solve_part(&scene, &key, steps)?;
            scene.set_transform(&key, transform)?;
        }
        inputs.remove(&key);
        if let Some(children) = scene.relations.dependents.get(&key) {
            for child in children {
                let deps = inputs.get_mut(child).unwrap();
                deps.remove(&key);
                if deps.is_empty() {
                    ready.insert(child.clone());
                }
            }
        }
    }
    if let Some(mut key) = inputs.keys().next() {
        let mut path = vec![];
        while !path.contains(&key) {
            path.push(key);
            key = inputs[key].first().unwrap();
        }
        path.drain(..path.iter().position(|&k| k == key).unwrap());
        path.push(key);
        path.reverse();
        return Err(unresolved(format!("placement cycle: {path:?}")));
    }
    Ok(scene)
}
