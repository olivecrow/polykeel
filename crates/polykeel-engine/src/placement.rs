use super::*;
use spatial::{AnchorRef as Ref, Placement, PlacementKind as P};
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
pub fn solve(doc: &SceneDocument, world: &mut WorldAssembly) -> Result<()> {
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
