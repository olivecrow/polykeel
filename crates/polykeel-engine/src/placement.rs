use super::*;
use spatial::{AnchorRef as Ref, Placement, PlacementKind as P};

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PathOrientation {
    #[default]
    Keep,
    Upright,
    Tangent,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SamplePathRequest {
    pub path: CurvePath,
    pub spacing: Option<f64>,
    pub count: Option<usize>,
    pub closed: Option<bool>,
    #[serde(default)]
    pub orientation: PathOrientation,
    pub forward: Option<Axis>,
    pub tolerance: Option<f64>,
}

impl Session {
    /// A scene-independent query. Only this explicit call returns placement records.
    pub fn sample_path(&self, req: SamplePathRequest) -> Result<Vec<k::PathPlacement>> {
        let distribution = match (req.spacing, req.count) {
            (Some(s), None) if s.is_finite() && s > 0. => k::PathDistribution::Spacing(s),
            (None, Some(n)) if n > 0 => k::PathDistribution::Count(n),
            _ => return Err(invalid("supply exactly one positive spacing or count")),
        };
        let (path, closed, tension) = distance_curve(req.path, req.closed)?;
        let frame = match req.orientation {
            PathOrientation::Keep => None,
            PathOrientation::Upright => Some(k::FrameMode::Upright),
            PathOrientation::Tangent => Some(k::FrameMode::Bishop),
        };
        let forward = axis_vector(req.forward.unwrap_or(Axis::PosZ));
        path.sample_by_distance(k::PathSampling {
            distribution,
            closed,
            tension,
            tolerance: req.tolerance.unwrap_or(0.0005),
            frame,
            forward,
        })
    }
}

pub(super) fn axis_vector(axis: Axis) -> DVec3 {
    match axis {
        Axis::PosX => DVec3::X,
        Axis::NegX => -DVec3::X,
        Axis::PosY => DVec3::Y,
        Axis::NegY => -DVec3::Y,
        Axis::PosZ => DVec3::Z,
        Axis::NegZ => -DVec3::Z,
    }
}

pub(super) fn distance_curve(
    path: CurvePath,
    requested_closed: Option<bool>,
) -> Result<(k::CurvePath, bool, f64)> {
    let mut closed = requested_closed.unwrap_or(false);
    let mut tension = 0.;
    // Take the original cubic controls before the legacy tessellation in nodes::curve.
    let path = match path {
        CurvePath::Polyline { points } => k::CurvePath::Polyline(points),
        CurvePath::CubicBezier { points } => k::CurvePath::CubicBezier(points),
        CurvePath::CatmullRom {
            points,
            closed: wrap,
            tension: value,
            ..
        } => {
            if requested_closed.zip(wrap).is_some_and(|(a, b)| a != b) {
                return Err(invalid("conflicting closed flags"));
            }
            closed = wrap.unwrap_or(closed);
            tension = value.unwrap_or_default();
            k::CurvePath::CatmullRom(points)
        }
    };
    Ok((path, closed, tension))
}

fn anchor(r: &AnchorRef) -> Ref {
    Ref {
        part: key(&r.part),
        anchor: Some(r.anchor.clone()),
    }
}
fn target(r: &RelationTarget) -> Ref {
    match r {
        RelationTarget::Part(p) => key(p).into(),
        RelationTarget::Anchor(a) => anchor(a),
    }
}
/// Only pose-producing relations require an early solve for world edits.
pub(super) fn moved_part(rule: &RelationDef) -> Option<&PartId> {
    use RelationDef::*;
    match rule {
        Attach { source, .. } => Some(&source.part),
        OffsetFrom { source, .. } | Align { source, .. } => Some(match source {
            RelationTarget::Part(p) => p,
            RelationTarget::Anchor(a) => &a.part,
        }),
        SupportedBy {
            mode: SupportMode::Solve,
            part,
            ..
        }
        | OnTopOf { part, .. }
        | Between { part, .. }
        | LookAt { part, .. }
        | AlongPath { part, .. }
        | SnapToSurface { part, .. } => Some(part),
        SupportedBy {
            mode: SupportMode::Validate,
            ..
        }
        | Inside { .. }
        | KeepClear { .. } => None,
    }
}

pub fn solve(doc: &SceneDocument, world: &mut WorldAssembly, validate: bool) -> Result<()> {
    use RelationDef::*;
    let mut rules = vec![];
    let mut supports = vec![];
    for relation in doc.relations.values() {
        let (part, kind) = match relation {
            Attach {
                source,
                target: t,
                align,
                ..
            } => (
                key(&source.part),
                P::Attach {
                    source: source.anchor.clone(),
                    target: anchor(t),
                    align: match align {
                        Alignment::Frame => spatial::AttachAlign::Frame,
                        Alignment::Position => spatial::AttachAlign::Position,
                    },
                },
            ),
            SupportedBy {
                part,
                support,
                mode,
                ..
            } => (
                key(part),
                P::SupportedBy {
                    support: key(support),
                    mode: match mode {
                        SupportMode::Solve => spatial::SupportMode::Solve,
                        SupportMode::Validate => spatial::SupportMode::Validate,
                    },
                },
            ),
            OnTopOf {
                part, support, gap, ..
            } => {
                if world.parts.contains_key(part.as_str()) {
                    supports.push((key(part), key(support)));
                }
                (
                    key(part),
                    P::OnTopOf {
                        support: key(support),
                        gap: gap.unwrap_or_default(),
                    },
                )
            }
            OffsetFrom {
                source,
                target: t,
                offset,
                ..
            } => {
                let a = target(source);
                (
                    a.part,
                    P::OffsetFrom {
                        source: a.anchor,
                        target: target(t),
                        offset: *offset,
                    },
                )
            }
            Align {
                source,
                target: t,
                axis,
                ..
            } => {
                let a = target(source);
                (
                    a.part,
                    P::Align {
                        source: a.anchor,
                        target: target(t),
                        axis: *axis,
                    },
                )
            }
            Between {
                part,
                start,
                end,
                t,
                ..
            } => (
                key(part),
                P::Between {
                    start: target(start),
                    end: target(end),
                    t: t.unwrap_or(0.5),
                },
            ),
            LookAt {
                part,
                target: t,
                up_hint,
                ..
            } => (
                key(part),
                P::LookAt {
                    target: target(t),
                    up_hint: up_hint.unwrap_or(DVec3::Y),
                },
            ),
            AlongPath { part, path, t, .. } => {
                if let Some(p) = world.parts.get_mut(part.as_str()) {
                    let pts = nodes::curve(path).sample(128)?;
                    let pos = t * (pts.len() - 1) as f64;
                    let i = (pos as usize).min(pts.len() - 2);
                    p.placed.set_transform(Transform3 {
                        translation: pts[i].lerp(pts[i + 1], pos - i as f64),
                        ..p.placed.transform
                    })?;
                }
                continue;
            }
            SnapToSurface {
                part,
                target,
                direction,
                max_distance,
                ..
            } => {
                if !world.parts.contains_key(part.as_str()) {
                    continue;
                }
                world.scene =
                    spatial::SceneAssembly::new(world.parts.values().map(|p| p.placed.clone()))?;
                let hits = selector::select(world, target)?;
                let targets = hits
                    .iter()
                    .map(|s| world.parts[&s.part].placed.key.clone())
                    .collect();
                (
                    key(part),
                    P::SnapToSurface {
                        targets,
                        direction: *direction,
                        max_distance: max_distance.unwrap_or(1e12),
                    },
                )
            }
            Inside { .. } | KeepClear { .. } => continue,
        };
        if world.parts.contains_key(part.part_id.as_str()) {
            if let P::Attach { target, .. } = &kind {
                world
                    .attachments
                    .insert((part.clone(), target.part.clone()));
            }
            rules.push(Placement { part, kind });
        }
    }
    world.scene =
        spatial::solve_placements(world.parts.values().map(|p| p.placed.clone()), &rules)?;
    for (p, s) in supports {
        world.scene.relations.add_support(&p, &s);
    }
    for p in world.parts.values_mut() {
        p.placed = world.scene.parts[&p.placed.key].clone();
    }
    if !validate {
        return Ok(());
    }
    for (id, relation) in &doc.relations {
        match relation {
            Inside {
                part,
                container,
                clearance,
                ..
            } if world.parts.contains_key(part.as_str()) => {
                let p = &world.part(part.as_str())?.placed;
                let q = &world.part(container.as_str())?.placed;
                let inverse = q.matrix().inverse();
                let gap = clearance.unwrap_or(0.);
                if !q.mesh.check_manifold_stats()?.is_closed_manifold()
                    || p.world_vertices()
                        .any(|v| !q.blas.contains_point(inverse.transform_point3(v), 1e-10))
                    || p.blas
                        .first_crossing(&q.blas, p.matrix(), q.matrix())
                        .is_some()
                    || gap > 0.
                        && p.blas
                            .closest_pair(&q.blas, p.matrix(), q.matrix())
                            .is_none_or(|pair| pair.distance() < gap)
                {
                    return Err(error(
                        DiagnosticCode::ClearanceBlocked,
                        format!("{id}: {part} outside {container} or below clearance {gap}"),
                    ));
                }
            }
            KeepClear {
                part,
                obstacles,
                clearance,
                ..
            } if world.parts.contains_key(part.as_str()) => {
                let p = &world.part(part.as_str())?.placed;
                let hits = polykeel_lint::check_clearance(
                    &world.scene,
                    polykeel_lint::ClearanceShape::Volume(p),
                    &[DVec3::ZERO],
                    &obstacles.iter().map(key).collect::<Vec<_>>(),
                    *clearance,
                    1e-6,
                )?;
                if let Some(hit) = hits.first() {
                    return Err(error(
                        hit.code,
                        format!(
                            "{id}: {part} and {} clearance {} < {} at {:?} / {:?}",
                            hit.obstacle.part_id,
                            hit.min_clearance,
                            hit.required,
                            hit.witness.first,
                            hit.witness.second
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
    Ok(())
}
