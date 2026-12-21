use super::*;
use polykeel_lint as lint;
mod geometry;

/// Validation-only edges and former neighbours matter even when a part was
/// deleted or moved completely outside its old support's bounds.
pub fn affected(
    before: &Snapshot,
    doc: &SceneDocument,
    world: &WorldAssembly,
    changed: &BTreeSet<PartId>,
) -> BTreeSet<String> {
    let mut neighbours = changed.clone();
    let old = &before.world.scene;
    let new = &world.scene;
    for id in changed {
        let k = key(id);
        let a = old.parts.get(&k).map(|q| q.world_aabb);
        let b = new.parts.get(&k).map(|q| q.world_aabb);
        for scene in [old, new] {
            neighbours.extend(
                scene
                    .affected_parts_for_change(&k, a, b)
                    .into_iter()
                    .map(|k| k.part_id),
            );
        }
    }
    let touches = |id: &PartId| neighbours.contains(id);
    doc.checks
        .iter()
        .filter_map(|(id, c)| {
            use CheckDef::*;
            let dirty = before.doc.checks.get(id) != Some(c)
                || match c {
                    Topology { parts, .. } => parts.iter().any(|p| changed.contains(p)),
                    Support { relations, .. } => relations.iter().any(|r| {
                        if doc.relations.get(r) != before.doc.relations.get(r) {
                            return true;
                        }
                        match &doc.relations[r] {
                            RelationDef::OnTopOf { part, support, .. }
                            | RelationDef::SupportedBy { part, support, .. } => {
                                touches(part) || touches(support)
                            }
                            _ => true,
                        }
                    }),
                    Penetration { parts, .. } | ExposedCoplanar { parts, .. } => {
                        parts.iter().any(touches) || doc.references != before.doc.references
                    }
                    FloorGap { parts, floor, .. } => touches(floor) || parts.iter().any(touches),
                    Sweep {
                        part,
                        pivot,
                        obstacles,
                        ..
                    } => touches(part) || touches(&pivot.part) || obstacles.iter().any(touches),
                    Clearance {
                        part, obstacles, ..
                    } => touches(part) || obstacles.iter().any(touches),
                    LodDeviation { part, .. } => {
                        changed.contains(part)
                            || doc.nodes != before.doc.nodes
                            || doc.cameras != before.doc.cameras
                    }
                };
            dirty.then(|| id.clone())
        })
        .collect()
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct CheckReport {
    pub revision: Revision,
    pub checks_run: Vec<String>,
    pub diagnostics: Vec<Diagnostic>,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub planar_redundancy: BTreeMap<String, lint::PlanarRedundancyReport>,
}
fn diagnostic(
    rev: Revision,
    id: &str,
    code: DiagnosticCode,
    parts: Vec<PartId>,
    measurement: Value,
    threshold: Value,
) -> Diagnostic {
    let key = std::iter::once(id)
        .chain(parts.iter().map(PartId::as_str))
        .collect::<Vec<_>>()
        .join(".");
    Diagnostic {
        diagnostic_id: Some(key),
        check_id: Some(id.into()),
        code,
        severity: if code == DiagnosticCode::InvalidGeometry {
            Severity::Fatal
        } else {
            Severity::Error
        },
        message: Some(format!("{id} {code:?}")),
        parts,
        features: vec![],
        measurement,
        threshold,
        witness: None,
        bounds: None,
        method: id.into(),
        source_nodes: vec![],
        suggested_actions: vec![],
        confidence: 1.,
        revision: rev,
        extensions: Default::default(),
    }
}
pub fn inspect_error(rev: Revision, e: PolykeelError) -> Diagnostic {
    let mut d = diagnostic(
        rev,
        "inspect",
        DiagnosticCode::InspectFailed,
        vec![],
        json!({}),
        json!({}),
    );
    d.message = Some(e.to_string());
    d
}
pub fn variant(
    doc: &SceneDocument,
    inputs: &eval::Inputs,
    cache: &cache::Cache,
    id: &PartId,
    v: Variant,
) -> Result<EvaluatedPart> {
    let mut doc = doc.clone();
    let p = patch::part(&mut doc, id)?;
    if v != Variant::Default && !p.variants.contains_key(&v) && p.variant != Some(v) {
        return Err(invalid(format!("missing {v:?} variant for {id}")));
    }
    p.variant = Some(v);
    let (world, _) = inputs.build(&doc, &mut cache.clone())?;
    Ok(world.part(id.as_str())?.clone())
}
fn violations(out: &mut CheckReport, id: &str, part: &PartId, items: Vec<lint::SweepViolation>) {
    for h in items {
        let mut d = diagnostic(
            out.revision,
            id,
            h.code,
            vec![part.clone(), h.obstacle.part_id],
            json!({"at":h.at,"range":h.range,"min_clearance":h.min_clearance,"uncertain":h.uncertain}),
            json!({"clearance":h.required}),
        );
        d.bounds = Aabb3::from_points(&[h.witness.first, h.witness.second]);
        d.witness = json!({"first":h.witness.first,"second":h.witness.second})
            .as_object()
            .cloned();
        if h.uncertain {
            d.confidence = 0.5
        }
        out.diagnostics.push(d);
    }
}
pub fn run(
    doc: &SceneDocument,
    world: &WorldAssembly,
    rev: Revision,
    req: &ValidateRequest,
    inputs: &eval::Inputs,
    cache: &cache::Cache,
) -> Result<CheckReport> {
    let mut out = CheckReport {
        revision: rev,
        ..Default::default()
    };
    for (path, p) in &world.parts {
        let metrics = lint::planar_redundancy(&p.evaluated.mesh, &p.mesh, &p.evaluated.provenance)?;
        out.planar_redundancy.insert(path.clone(), metrics);
    }
    let scene = &world.scene;
    let placed = |id: &PartId| {
        scene
            .parts
            .get(&key(id))
            .ok_or_else(|| invalid(format!("inactive check target {id}")))
    };
    let ids = req
        .checks
        .clone()
        .unwrap_or_else(|| doc.checks.keys().cloned().collect());
    for id in &ids {
        use CheckDef::*;
        let check = doc
            .checks
            .get(id)
            .ok_or_else(|| invalid(format!("unknown check {id}")))?;
        let diag = |code, parts, m, t| diagnostic(rev, id, code, parts, m, t);
        match check {
            Topology { parts, .. } => {
                for p in parts {
                    let report = lint::check_topology(&placed(p)?.mesh);
                    for code in report.codes {
                        let s = report.stats;
                        let mut d = diag(
                            code,
                            vec![p.clone()],
                            json!({"components":report.components,"boundary_edges":s.boundary_edges,"non_manifold_edges":s.non_manifold_edges,"degenerate_faces":s.degenerate_faces}),
                            json!({"closed":true}),
                        );
                        d.diagnostic_id = Some(format!("{id}.{p}.{}", name(code)));
                        out.diagnostics.push(d);
                    }
                }
            }
            Penetration {
                parts, tolerance, ..
            } => {
                for h in lint::check_penetration(scene, &[]) {
                    if h.parts.iter().all(|k| parts.contains(&k.part_id)) {
                        let limit = tolerance.unwrap_or_default();
                        let depth = if limit > 0. {
                            let [first, second] = &h.parts;
                            let d =
                                geometry::convex_depth(&scene.parts[first], &scene.parts[second])?;
                            if d <= limit + 1e-12 {
                                continue;
                            }
                            Some(d)
                        } else {
                            None
                        };
                        let mut measurement = json!({"containment":h.containment});
                        if let Some(d) = depth {
                            measurement["depth_m"] = json!(d);
                        }
                        let mut d = diag(
                            h.code,
                            h.parts.map(|k| k.part_id).to_vec(),
                            measurement,
                            json!({"tolerance":tolerance.unwrap_or_default()}),
                        );
                        d.bounds = Aabb3::from_points(&[h.witness]);
                        out.diagnostics.push(d);
                    }
                }
            }
            Support {
                relations,
                max_gap,
                min_area_ratio,
                ..
            } => {
                let mut seen = BTreeSet::new();
                for relation in relations {
                    let (RelationDef::SupportedBy { part, .. } | RelationDef::OnTopOf { part, .. }) =
                        &doc.relations[relation]
                    else {
                        return Err(invalid("not a support relation"));
                    };
                    if !seen.insert(part) {
                        continue;
                    }
                    let s =
                        lint::check_support(scene, &key(part), *max_gap, *min_area_ratio, None)?;
                    if let Some(code) = s.code {
                        let mut parts = vec![part.clone()];
                        parts.extend(s.supports.into_iter().map(|k| k.part_id));
                        out.diagnostics.push(diag(code,parts,json!({"area_ratio":s.area_ratio,"contact_area":s.contact_area,"gap_range":s.gap_range}),json!({"max_gap":max_gap,"min_area_ratio":min_area_ratio})));
                    }
                }
            }
            Sweep {
                part,
                pivot,
                range_deg,
                obstacles,
                clearance,
                tolerance,
                ..
            } => {
                let q = placed(&pivot.part)?;
                let (position, frame) = q.world_anchor(Some(&pivot.anchor))?;
                let axis = q.anchors[&pivot.anchor].axis.map_or(frame * DVec3::Y, |a| {
                    q.matrix().transform_vector3(a).normalize()
                });
                let sweep = lint::DoorSweep {
                    door: key(part),
                    pivot: position,
                    axis,
                    range_deg: range_deg.to_array(),
                    obstacles: obstacles.iter().map(key).collect(),
                    clearance: *clearance,
                    tolerance: *tolerance,
                };
                violations(&mut out, id, part, lint::check_door_sweep(scene, &sweep)?);
            }
            Clearance {
                part,
                obstacles,
                clearance,
                ..
            } => violations(
                &mut out,
                id,
                part,
                lint::check_clearance(
                    scene,
                    lint::ClearanceShape::Volume(placed(part)?),
                    &[DVec3::ZERO],
                    &obstacles.iter().map(key).collect::<Vec<_>>(),
                    *clearance,
                    1e-5,
                )?,
            ),
            FloorGap {
                parts,
                floor,
                max_gap,
                ..
            } => {
                let b = placed(floor)?.world_aabb;
                let profile = Profile2D::new(
                    vec![
                        DVec2::new(b.min.x, b.min.z),
                        DVec2::new(b.max.x, b.min.z),
                        DVec2::new(b.max.x, b.max.z),
                        DVec2::new(b.min.x, b.max.z),
                    ],
                    vec![],
                )?;
                for h in lint::check_floor_gap(
                    &profile,
                    b.max.y,
                    *max_gap,
                    parts.iter().map(placed).collect::<Result<Vec<_>>>()?,
                )? {
                    let mut d = diag(
                        h.code,
                        parts.clone(),
                        json!({"area":h.area,"point":h.witness}),
                        json!({"max_gap":max_gap}),
                    );
                    d.bounds = Some(h.bounds);
                    out.diagnostics.push(d);
                }
            }
            ExposedCoplanar {
                parts, tolerance, ..
            } => {
                let mut options = lint::CoplanarOptions::default();
                if let Some(t) = tolerance {
                    options.max_distance = *t;
                }
                for h in lint::check_exposed_coplanar(scene, options)? {
                    if let Some(code) = h.code
                        && h.parts.iter().all(|k| parts.contains(&k.part_id))
                    {
                        let mut d = diag(
                            code,
                            h.parts.map(|k| k.part_id).to_vec(),
                            json!({"area":h.area,"distance":h.distance,"angle":h.angle_deg}),
                            json!({"tolerance":tolerance}),
                        );
                        d.bounds = Aabb3::from_points(&[h.witness]);
                        out.diagnostics.push(d);
                    }
                }
            }
            LodDeviation {
                part,
                reference,
                variant: v,
                max_distance,
                max_silhouette_delta,
                cameras,
                ..
            } => {
                let high = variant(doc, inputs, cache, part, *reference)?;
                let low = variant(doc, inputs, cache, part, *v)?;
                let h = lint::check_lod_deviation(&high.mesh, &low.mesh, *max_distance)?;
                let mut measurement = json!({"distance":h.max_distance,"samples":h.samples});
                let mut threshold = json!({"max_distance":max_distance});
                let mut failed = h.code.is_some();
                if let (Some(limit), Some(names)) = (max_silhouette_delta, cameras) {
                    let mut views = BTreeMap::new();
                    for camera in names {
                        let delta =
                            geometry::silhouette(&high.placed, &low.placed, &doc.cameras[camera])?;
                        failed |= delta > *limit;
                        views.insert(camera, delta);
                    }
                    measurement["silhouette_delta"] = json!(views);
                    threshold["max_silhouette_delta"] = json!(limit);
                }
                if failed {
                    out.diagnostics.push(diag(
                        DiagnosticCode::LodDeviation,
                        vec![part.clone()],
                        measurement,
                        threshold,
                    ));
                }
            }
        }
        out.checks_run.push(id.clone());
    }
    for d in &mut out.diagnostics {
        d.source_nodes = d
            .parts
            .iter()
            .filter_map(|p| world.parts.get(p.as_str()).map(|p| p.node.clone()))
            .collect();
        if d.bounds.is_none() {
            d.bounds = d
                .parts
                .iter()
                .filter_map(|p| placed(p).ok().map(|q| q.world_aabb))
                .reduce(Aabb3::union);
        }
    }
    out.passed = !out
        .diagnostics
        .iter()
        .any(|d| matches!(d.severity, Severity::Fatal | Severity::Error));
    Ok(out)
}
impl Session {
    pub fn check(&mut self, req: ValidateRequest) -> Result<CheckReport> {
        self.ensure()?;
        let out = run(
            self.document()?,
            self.world()?,
            self.revision,
            &req,
            &self.inputs,
            &self.cache,
        )?;
        self.diagnostics = out.diagnostics.clone();
        Ok(out)
    }
}
