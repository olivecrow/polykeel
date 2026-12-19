use super::*;
use SelectorDomain as Domain;
use k::Generated;
use polykeel_mesh::PolyFace;
use selector::{Context, edges, vertices};
fn fall_curve(c: FalloffCurve) -> k::Falloff {
    match c {
        FalloffCurve::Linear => k::Falloff::Linear,
        FalloffCurve::Smoothstep => k::Falloff::Smoothstep,
        FalloffCurve::Constant => k::Falloff::Constant,
    }
}
pub fn falloff(mask: &SpatialMask, t: Transform3) -> Result<k::SpatialFalloffMask> {
    use SpatialMask::*;
    let (Sphere {
        space,
        falloff,
        curve,
        distance_metric,
        invert,
        ..
    }
    | Box {
        space,
        falloff,
        curve,
        distance_metric,
        invert,
        ..
    }
    | Plane {
        space,
        falloff,
        curve,
        distance_metric,
        invert,
        ..
    }
    | Capsule {
        space,
        falloff,
        curve,
        distance_metric,
        invert,
        ..
    }) = mask;
    let mat = if *space == Space::World {
        t.matrix()?.inverse()
    } else {
        DMat4::IDENTITY
    };
    let point = |v| mat.transform_point3(v);
    let scale = mat.transform_vector3(DVec3::X).length();
    let shape = match *mask {
        Sphere { center, radius, .. } => k::MaskShape::Sphere {
            center: point(center),
            radius: radius * scale,
        },
        Box { min, size, .. } => k::MaskShape::Box {
            center: point(min + size * 0.5),
            size: size * scale,
        },
        Plane { origin, normal, .. } => k::MaskShape::Plane {
            origin: point(origin),
            normal: mat.inverse().transpose().transform_vector3(normal),
        },
        Capsule {
            start, end, radius, ..
        } => k::MaskShape::Capsule {
            start: point(start),
            end: point(end),
            radius: radius * scale,
        },
    };
    Ok(k::SpatialFalloffMask {
        shape,
        falloff: *falloff * scale,
        curve: fall_curve(*curve),
        distance: if matches!(
            distance_metric,
            Some(DistanceMetric::Connected | DistanceMetric::Geodesic)
        ) {
            k::DistanceMode::Connected
        } else {
            k::DistanceMode::Euclidean
        },
        invert: invert.unwrap_or(false),
        strength: 1.,
        preserve: BTreeSet::new(),
    })
}
fn protected(m: &PolyMesh, flags: &[Preserve]) -> Result<k::VertexSet> {
    let mut out = BTreeSet::new();
    if flags.contains(&Preserve::Anchors) {
        for a in m.anchors.values() {
            if let Some((i, _)) = m.vertices.iter().enumerate().min_by(|(_, x), (_, y)| {
                x.distance_squared(a.position)
                    .total_cmp(&y.distance_squared(a.position))
            }) {
                out.insert(i as u32);
            }
        }
    }
    if flags.contains(&Preserve::Creases) {
        for &(a, b) in m.edge_creases.keys() {
            out.extend([a, b]);
        }
    }
    if flags.contains(&Preserve::Boundary) || flags.contains(&Preserve::FaceGroups) {
        let adj = m.adjacency()?;
        for (&(a, b), hs) in &adj.incidence {
            let group = |h: usize| &m.faces[adj.half_edges[h].face].face_group;
            if flags.contains(&Preserve::Boundary) && hs.len() == 1
                || flags.contains(&Preserve::FaceGroups)
                    && hs.iter().any(|&h| group(h) != group(hs[0]))
            {
                out.extend([a, b]);
            }
        }
    }
    Ok(out)
}
pub fn cage(
    m: &mut Generated,
    part: &PartId,
    node: &NodeId,
    transform: Transform3,
    offset: f64,
    regions: &[RegionOffset],
) -> Result<()> {
    let tri = k::surface_trimesh(m)?;
    let mut result = if offset == 0. {
        tri.clone()
    } else {
        k::make_projection_cage(&tri, offset)?
    };
    for r in regions {
        let ids = Context {
            part,
            node,
            tags: &[],
            m,
        }
        .local(&r.selector, transform)?;
        let variant = if r.offset == 0. {
            tri.clone()
        } else {
            k::make_projection_cage(&tri, r.offset)?
        };
        for i in vertices(m, r.selector.domain, &ids)? {
            result.positions[i as usize] = variant.positions[i as usize];
        }
    }
    m.mesh.vertices = result.positions;
    if k::surface_trimesh(m)?.indices != tri.indices {
        return Err(error(
            DiagnosticCode::CageTopologyMismatch,
            "cage changed triangulation",
        ));
    }
    Ok(())
}
fn axis(axis: &Option<ProjectionAxis>) -> DVec3 {
    match axis {
        Some(ProjectionAxis::Direction(v)) => *v,
        Some(ProjectionAxis::Axis(a)) => placement::axis_vector(*a),
        None => DVec3::Y,
    }
}
/// A common phase is only meaningful for the last author of a channel.
/// Use the projected mesh, even if later edits change which face axes occur.
pub fn check_tile_instances<'a>(
    id: &PartId,
    copies: &[(&InstanceId, &InstanceDef)],
    steps: impl Iterator<Item = (&'a ModifierDef, &'a PolyMesh, Transform3)>,
) -> Result<()> {
    use ModifierDef::*;
    struct Mapping {
        pose: Transform3,
        gradients: Vec<[DVec3; 2]>,
        selective: bool,
    }
    let mut channels = BTreeMap::<&str, Mapping>::new();
    for (op, mesh, pose) in steps {
        match op {
            UvProject {
                channel,
                method,
                tile_size: size,
                axis: a,
                rotate_deg,
                check_instance_phase,
                ..
            } => {
                channels.remove(channel.as_str());
                if *check_instance_phase == Some(true) {
                    let gradients = k::tile_gradients(
                        mesh,
                        pose.matrix()?,
                        (*method == UvMethod::Planar).then(|| axis(a)),
                        tile_size(size.as_ref()),
                        rotate_deg.unwrap_or_default(),
                    )?;
                    channels.insert(
                        channel,
                        Mapping {
                            pose,
                            gradients,
                            selective: false,
                        },
                    );
                }
            }
            TransferSurface { uv_channels, .. } => {
                for c in uv_channels {
                    channels.remove(c.as_str());
                }
            }
            UvTransform {
                channel,
                scale,
                rotate_deg,
                flip_u,
                flip_v,
                ..
            } => {
                let Some(mapping) = channels.get_mut(channel.as_str()) else {
                    continue;
                };
                let mut scale = scale.unwrap_or(DVec2::ONE);
                if flip_u.unwrap_or(false) {
                    scale.x *= -1.;
                }
                if flip_v.unwrap_or(false) {
                    scale.y *= -1.;
                }
                let angle = rotate_deg.unwrap_or_default();
                // Offset and pivot cancel between copies. A face-specific
                // linear map has no single phase test for the whole channel.
                if scale == DVec2::ONE && angle == 0. {
                    continue;
                }
                mapping.selective |= op.selector().is_some();
                let (s, c) = angle.to_radians().sin_cos();
                for pair in &mut mapping.gradients {
                    let u = pair[0] * scale.x;
                    let v = pair[1] * scale.y;
                    *pair = [c * u - s * v, s * u + c * v];
                }
            }
            _ => {}
        }
    }
    for (channel, mapping) in channels {
        let base = mapping.pose.matrix()?;
        for (name, instance) in copies {
            let matrix = instance.transform.matrix()?;
            let delta = instance.transform.translation - mapping.pose.translation;
            let incompatible = [DVec3::X, DVec3::Y, DVec3::Z].into_iter().any(|d| {
                !matrix
                    .transform_vector3(d)
                    .abs_diff_eq(base.transform_vector3(d), 1e-10)
            });
            let problem = if mapping.selective && delta != DVec3::ZERO {
                Some("face-specific UV scale, flip or rotation")
            } else if incompatible
                || mapping.gradients.iter().flatten().any(|g| {
                    let d = g.dot(delta);
                    !d.is_finite() || (d - d.round()).abs() > 1e-4
                })
            {
                Some("incompatible world tile phase or axes")
            } else {
                None
            };
            if let Some(reason) = problem {
                return Err(error(
                    DiagnosticCode::UvMappingAmbiguous,
                    format!(
                        "part '{id}', instance '{name}', {channel}: {reason}. Use whole tile shifts, local UVs or a separate part."
                    ),
                ));
            }
        }
    }
    Ok(())
}

pub fn changes_geometry(op: &ModifierDef) -> bool {
    use ModifierDef::*;
    !matches!(
        op,
        SmoothShading { .. }
            | TransferSurface { .. }
            | EdgeFinish { width: 0., .. }
            | Crease { .. }
            | UvSeam { .. }
            | HardEdge { .. }
            | UvProject { .. }
            | UvTransform { .. }
    )
}
pub fn uses_world_space(op: &ModifierDef) -> bool {
    use ModifierDef::*;
    let target_world =
        |t: &EditTarget| matches!(t,EditTarget::Selector(s) if selector::uses_world(s));
    if op.selector().is_some_and(selector::uses_world)
        || matches!(op,SoftMove{target,..} if target_world(target))
    {
        return true;
    }
    let mask = match op {
        ProjectVertices { .. }
        | TransferSurface { .. }
        | Bisect {
            space: Space::World,
            ..
        } => return true,
        UvProject {
            method: UvMethod::WorldTiled,
            ..
        }
        | UvProject {
            space: Some(Space::World),
            ..
        }
        | SoftMove {
            space: Some(Space::World),
            ..
        } => return true,
        ProjectionCage { region_offsets, .. } => {
            return region_offsets
                .iter()
                .flatten()
                .any(|r| selector::uses_world(&r.selector));
        }
        MeshEdit { edits, .. } => {
            return edits.iter().any(|e| {
                e.target().is_some_and(target_world)
                    || matches!(
                        e,
                        polykeel_ir::MeshEdit::Transform {
                            space: Some(Space::World),
                            ..
                        }
                    )
            });
        }
        Fair { mask, .. }
        | Subdivide { mask, .. }
        | Displace { mask, .. }
        | FieldBlend { mask, .. } => mask.as_deref(),
        _ => None,
    };
    matches!(
        mask,
        Some(
            SpatialMask::Sphere {
                space: Space::World,
                ..
            } | SpatialMask::Box {
                space: Space::World,
                ..
            } | SpatialMask::Plane {
                space: Space::World,
                ..
            } | SpatialMask::Capsule {
                space: Space::World,
                ..
            }
        )
    )
}
pub struct Stack<'a> {
    pub id: &'a PartId,
    pub part: &'a PartDef,
    pub transform: Transform3,
    pub poses: &'a BTreeMap<PartId, Transform3>,
    pub source: &'a NodeOp,
    pub revision: Revision,
    pub profile: CheckpointProfile,
    pub cache: &'a cache::Cache,
}
impl Stack<'_> {
    fn select(&self, m: &Generated, s: &SelectorAst) -> Result<Vec<u32>> {
        Context {
            part: self.id,
            node: &self.part.geometry,
            tags: &self.part.tags,
            m,
        }
        .local(s, self.transform)
    }
    fn target(&self, m: &Generated, target: &EditTarget) -> Result<(Domain, Vec<u32>)> {
        match target {
            EditTarget::Selector(s) => Ok((s.domain, self.select(m, s)?)),
            EditTarget::Snapshot(s) if &s.part == self.id && s.instance.is_none() => {
                selector::snapshot(
                    m,
                    s.element
                        .as_ref()
                        .ok_or_else(|| invalid("missing element"))?,
                )
            }
            EditTarget::Element(e) if &e.part == self.id && e.instance.is_none() => {
                let d = selector::domain(e.kind);
                let hash = k::surface_trimesh(m)?.geometry_hash()?;
                e.validate_snapshot(self.revision, hash, selector::count(m, d)?)?;
                Ok((d, e.indices.clone()))
            }
            _ => Err(invalid("edit target must address this part")),
        }
    }
    fn edit(&self, m: &mut Generated, e: &MeshEdit) -> Result<()> {
        use MeshEdit::*;
        let ids = |t: &EditTarget, d: Domain| -> Result<Vec<u32>> {
            let (kind, mut ids) = self.target(m, t)?;
            if kind != d || ids.is_empty() {
                return Err(invalid("wrong or empty edit domain"));
            }
            ids.sort_unstable_by(|x, y| y.cmp(x));
            Ok(ids)
        };
        let edits: Vec<_> = match e {
            AddVertex { position, .. } => vec![k::MeshEdit::AddVertex(*position)],
            MoveVertex {
                target,
                position,
                translation,
                ..
            } => ids(target, Domain::Vertex)?
                .into_iter()
                .map(|vertex| k::MeshEdit::MoveVertex {
                    vertex,
                    position: position
                        .unwrap_or(m.vertices[vertex as usize] + translation.unwrap_or_default()),
                })
                .collect(),
            DeleteVertex { target, .. } => ids(target, Domain::Vertex)?
                .into_iter()
                .map(k::MeshEdit::DeleteVertex)
                .collect(),
            ConnectEdge {
                vertices: [a, b], ..
            } => vec![k::MeshEdit::ConnectEdge((*a, *b))],
            SplitEdge { target, t, .. } => {
                let es = edges(m)?;
                ids(target, Domain::Edge)?
                    .into_iter()
                    .map(|i| k::MeshEdit::SplitEdge {
                        edge: es[i as usize],
                        t: t.unwrap_or(0.5),
                    })
                    .collect()
            }
            InsetFace { target, width, .. } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| k::MeshEdit::InsetFace {
                    face: i as usize,
                    width: *width,
                })
                .collect(),
            ExtrudeFace {
                target, distance, ..
            } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| k::MeshEdit::ExtrudeFace {
                    face: i as usize,
                    distance: *distance,
                })
                .collect(),
            DeleteFace { target, .. } => ids(target, Domain::Face)?
                .into_iter()
                .map(|i| k::MeshEdit::DeleteFace(i as usize))
                .collect(),
            CreateFace { vertices, tags, .. } => {
                if vertices.len() < 3 || vertices.iter().any(|&i| i as usize >= m.vertices.len()) {
                    return Err(invalid("invalid face vertices"));
                }
                let provenance = m.provenance.intern(nodes::record(
                    "mesh_edit",
                    tags.clone().unwrap_or_default(),
                )?)?;
                m.mesh.faces.push(PolyFace {
                    vertices: vertices.clone(),
                    corners: vec![],
                    material_slot: self
                        .part
                        .material
                        .clone()
                        .unwrap_or(MaterialSlotId::new("default")?),
                    face_group: None,
                    provenance,
                });
                return Ok(());
            }
            DissolveEdge { target, .. } => {
                let es = edges(m)?;
                for i in ids(target, Domain::Edge)? {
                    k::dissolve_edge(m, es[i as usize])?;
                }
                return Ok(());
            }
            Transform {
                target,
                translation,
                rotation_xyzw,
                scale,
                pivot,
                space,
                ..
            } => {
                let (kind, ids) = self.target(m, target)?;
                let mat = if *space == Some(Space::World) {
                    self.part.transform.matrix()?
                } else {
                    DMat4::IDENTITY
                };
                let pivot = pivot.unwrap_or_default();
                vertices(m, kind, &ids)?
                    .into_iter()
                    .map(|vertex| {
                        let v = mat.transform_point3(m.vertices[vertex as usize]);
                        let v = pivot
                            + rotation_xyzw.unwrap_or(DQuat::IDENTITY)
                                * (scale.unwrap_or(DVec3::ONE) * (v - pivot))
                            + translation.unwrap_or_default();
                        k::MeshEdit::MoveVertex {
                            vertex,
                            position: mat.inverse().transform_point3(v),
                        }
                    })
                    .collect()
            }
            Tag {
                target,
                tag,
                remove,
                ..
            } => {
                let (kind, ids) = self.target(m, target)?;
                let selected = vertices(m, kind, &ids)?;
                for (i, f) in m.mesh.faces.iter_mut().enumerate() {
                    if if matches!(kind, Domain::Face | Domain::FaceGroup) {
                        !ids.contains(&(i as u32))
                    } else {
                        !f.vertices.iter().any(|v| selected.contains(v))
                    } {
                        continue;
                    }
                    let mut r = m
                        .provenance
                        .get(f.provenance)
                        .cloned()
                        .ok_or_else(|| invalid("missing provenance"))?;
                    r.tags.retain(|t| t != tag);
                    if !remove.unwrap_or(false) {
                        r.tags.push(tag.clone());
                    }
                    f.provenance = m.provenance.intern(r)?;
                }
                return Ok(());
            }
        };
        let tag = match e {
            ExtrudeFace { tag, .. } | InsetFace { tag, .. } => tag.as_deref(),
            _ => None,
        };
        m.apply_edits(&edits, tag)
    }
    pub fn apply(
        &self,
        m: &mut Generated,
        op: &ModifierDef,
        summary: &mut EvalSummary,
    ) -> Result<Option<cache::StageReport>> {
        use ModifierDef as M;
        let selection = op
            .selector()
            .map(|s| self.select(m, s).map(|ids| (s.domain, ids)))
            .transpose()?;
        let selected_edges = || -> Result<BTreeSet<Edge>> {
            let es = edges(m)?;
            if let Some((d, ids)) = &selection {
                if *d == Domain::Edge {
                    return Ok(ids.iter().map(|i| es[*i as usize]).collect());
                }
                let vs = vertices(m, *d, ids)?;
                Ok(es
                    .into_iter()
                    .filter(|(a, b)| vs.contains(a) && vs.contains(b))
                    .collect())
            } else {
                Ok(es.into_iter().collect())
            }
        };
        let locks = |p: &Option<Vec<Preserve>>| -> Result<k::VertexSet> {
            let mut v = protected(m, p.as_deref().unwrap_or_default())?;
            if let Some((d, ids)) = &selection {
                let selected = vertices(m, *d, ids)?;
                v.extend((0..m.vertices.len() as u32).filter(|i| !selected.contains(i)));
            }
            Ok(v)
        };
        let mask = |s: &Option<Box<SpatialMask>>| {
            s.as_ref()
                .map(|s| falloff(s, self.part.transform))
                .transpose()
        };
        match op {
            M::Crease {
                strength: Some(0.), ..
            } => {}
            M::Crease {
                sharpness,
                strength,
                ..
            } => {
                let es = selected_edges()?;
                for e in es {
                    m.mesh
                        .edge_creases
                        .insert(e, sharpness * strength.unwrap_or(1.));
                }
            }
            M::HardEdge { .. } => {
                let es = selected_edges()?;
                m.mesh.hard_edges.extend(es);
            }
            M::UvSeam { .. } => {
                let es = selected_edges()?;
                m.mesh.uv_seams.extend(es);
            }
            M::SmoothShading { angle_deg, .. } => {
                let mut smooth = k::auto_smooth(m, *angle_deg)?;
                if let Some((domain, ids)) = &selection {
                    let selected = vertices(m, *domain, ids)?;
                    for (i, (before, after)) in m.faces.iter().zip(&mut smooth.faces).enumerate() {
                        let apply = if matches!(*domain, Domain::Face | Domain::FaceGroup) {
                            ids.binary_search(&(i as u32)).is_ok()
                        } else {
                            before.vertices.iter().any(|v| selected.contains(v))
                        };
                        if !apply {
                            after.corners.clone_from(&before.corners);
                        }
                    }
                }
                m.mesh = smooth;
            }
            M::Subdivide {
                preview_levels,
                final_levels,
                boundary,
                mask: s,
                preserve,
                strength,
                ..
            } => {
                let levels = if self.profile == CheckpointProfile::Final {
                    *final_levels
                } else {
                    *preview_levels
                };
                let locked = locks(preserve)?;
                let weights = if s.is_none() && locked.is_empty() && strength.is_none() {
                    None
                } else {
                    let mut w = mask(s)?
                        .map(|s| s.weights(m))
                        .transpose()?
                        .unwrap_or_else(|| vec![1.; m.vertices.len()]);
                    for val in &mut w {
                        *val *= strength.unwrap_or(1.);
                    }
                    for i in locked {
                        w[i as usize] = 0.;
                    }
                    Some(w)
                };
                m.mesh = k::subdivide_catmull_clark(
                    m,
                    levels as usize,
                    &m.edge_creases,
                    weights.as_deref(),
                    *boundary == Boundary::Preserve,
                )?;
            }
            M::Fair {
                method,
                iterations,
                strength,
                mask: s,
                preserve,
                ..
            } => {
                let method = match method {
                    FairMethod::Laplacian => k::FairMethod::Laplacian,
                    FairMethod::Taubin => k::FairMethod::Taubin,
                };
                m.mesh = k::fair_mesh(
                    m,
                    method,
                    *iterations as usize,
                    strength.unwrap_or(1.),
                    mask(s)?.as_ref(),
                    &locks(preserve)?,
                )?;
            }
            M::Displace {
                amount,
                frequency,
                seed,
                mask: s,
                direction,
                preserve,
                strength,
                ..
            } => {
                let mut out = k::displace_mesh(
                    m,
                    *amount * strength.unwrap_or(1.),
                    frequency.unwrap_or(1.),
                    seed.unwrap_or_default(),
                    mask(s)?.as_ref(),
                    *direction,
                )?;
                for i in locks(preserve)? {
                    out.vertices[i as usize] = m.vertices[i as usize];
                }
                m.mesh = out;
            }
            M::QemDecimate {
                target_ratio,
                max_error,
                preserve,
                ..
            } => {
                let tris = m.faces.iter().map(|f| f.vertices.len() - 2).sum::<usize>();
                let t = k::qem_decimate_poly(
                    m,
                    ((tris as f64 * target_ratio).round() as usize).max(1),
                    max_error.unwrap_or(f64::INFINITY),
                    preserve
                        .as_ref()
                        .is_none_or(|p| p.contains(&Preserve::Boundary)),
                    true,
                )?;
                *m = nodes::polygonize(t, m.provenance.clone(), "qem")?;
            }
            M::ProjectionCage {
                offset,
                region_offsets,
                ..
            } => cage(
                m,
                self.id,
                &self.part.geometry,
                self.part.transform,
                *offset,
                region_offsets.as_deref().unwrap_or_default(),
            )?,
            M::FieldBlend {
                field,
                mode,
                k,
                mask: s,
                strength,
                preserve,
                ..
            } => {
                let field = self.cache.field(field)?;
                // An unmodified field source still has its exact signed distance
                // function and extraction grid. Blend before resampling it.
                if let NodeOp::FieldSurface {
                    field: input,
                    method,
                    voxel_size,
                    bounds,
                    max_cells,
                    mask: None,
                    ..
                } = self.source
                    && self
                        .part
                        .modifiers
                        .first()
                        .is_some_and(|first| first.id() == op.id())
                    && selection.is_none()
                    && s.is_none()
                    && preserve.is_none()
                    && strength.unwrap_or(1.) == 1.
                {
                    use polykeel_field::SdfNode;
                    let a = Box::new(self.cache.field(input)?.clone());
                    let b = Box::new(field.clone());
                    let combined = match mode {
                        BlendMode::SmoothUnion => SdfNode::SmoothUnion { a, b, k: *k },
                        BlendMode::SmoothDifference => SdfNode::SmoothDifference { a, b, k: *k },
                    };
                    let mut next = nodes::field_mesh(
                        &combined,
                        *method,
                        *bounds,
                        *voxel_size,
                        *max_cells,
                        op.id().as_str(),
                    )?;
                    next.mesh.anchors.clone_from(&m.anchors);
                    if let Some(slot) = &self.part.material {
                        for f in &mut next.mesh.faces {
                            f.material_slot = slot.clone();
                        }
                    }
                    *m = next;
                    return Ok(None);
                }
                let locked = locks(preserve)?;
                let weights = mask(s)?.map(|s| s.weights(m)).transpose()?;
                // Project the current zero set along its outward normals using
                // smooth-min(d_mesh, d_field) at d_mesh = 0. Preserve connectivity.
                let mut normals = vec![DVec3::ZERO; m.vertices.len()];
                let t = k::surface_trimesh(m)?;
                for f in t.indices {
                    let [a, b, c] = f.map(|i| m.vertices[i as usize]);
                    for i in f {
                        normals[i as usize] += (b - a).cross(c - a);
                    }
                }
                let sign = if *mode == BlendMode::SmoothUnion {
                    1.
                } else {
                    -1.
                };
                for (i, p) in m.mesh.vertices.iter_mut().enumerate() {
                    if locked.contains(&(i as u32)) {
                        continue;
                    }
                    let d = field.eval(*p);
                    let h = 0.5 * (1. - d / k).clamp(0., 2.);
                    *p += normals[i].normalize_or_zero()
                        * sign
                        * h
                        * (*k * (1. - h) - d)
                        * weights.as_ref().map_or(1., |w| w[i])
                        * strength.unwrap_or(1.);
                }
            }
            M::Bend {
                axis,
                pivot,
                interval,
                ..
            }
            | M::Taper {
                axis,
                pivot,
                interval,
                ..
            }
            | M::Twist {
                axis,
                pivot,
                interval,
                ..
            } => {
                let mode = match op {
                    M::Bend {
                        angle_deg, toward, ..
                    } => k::AxisDeform::Bend {
                        angle_deg: *angle_deg,
                        toward: placement::axis_vector(*toward),
                    },
                    M::Twist { angle_deg, .. } => k::AxisDeform::Twist {
                        angle_deg: *angle_deg,
                    },
                    M::Taper { end_scale, .. } => k::AxisDeform::Taper {
                        end_scale: *end_scale,
                    },
                    _ => unreachable!(),
                };
                m.mesh = k::deform_axis(m, placement::axis_vector(*axis), *pivot, *interval, mode)?;
            }
            M::CurveDeform {
                path,
                axis,
                source,
                tolerance,
                ..
            } => {
                let (curve, _, tension) = placement::distance_curve(path.clone(), Some(false))?;
                m.mesh = curve.deform(
                    m,
                    placement::axis_vector(*axis),
                    *source,
                    tension,
                    tolerance.unwrap_or(0.0005),
                )?;
            }
            M::ProjectVertices {
                target_parts,
                direction,
                max_distance,
                normal_offset,
                keep_on_miss,
                ..
            } => {
                let Some((Domain::Vertex, ids)) = selection else {
                    return Err(invalid("project_vertices requires a vertex selector"));
                };
                let mut targets = Vec::new();
                for id in target_parts.iter().filter(|id| *id != self.id) {
                    let mut target = self.cache.parts[id].1.placed.clone();
                    if let Some(&pose) = self.poses.get(id) {
                        target.set_transform(pose)?;
                    }
                    targets.push(target);
                }
                let tlas = spatial::WorldTlas::build(&targets)?;
                let (mesh, kept_on_miss) = k::project_vertices(
                    m,
                    &ids,
                    self.transform,
                    *normal_offset,
                    *keep_on_miss,
                    |origin| {
                        tlas.raycast_filtered(origin, *direction, *max_distance, |key| {
                            &key.part_id != self.id
                        })
                        .map(|h| (h.hit.position, h.hit.normal))
                    },
                )?;
                m.mesh = mesh;
                return Ok(Some(cache::StageReport::Projection(ProjectionCounts {
                    projected: ids.len() - kept_on_miss,
                    kept_on_miss,
                })));
            }
            M::TransferSurface {
                source_part,
                max_distance,
                normals,
                uv_channels,
                materials,
                ..
            } => {
                let mut source = self.cache.parts[source_part].1.placed.clone();
                if let Some(&pose) = self.poses.get(source_part) {
                    source.set_transform(pose)?;
                }
                let report = transfer::apply(
                    &mut m.mesh,
                    self.transform,
                    &source,
                    transfer::Options {
                        max_distance: *max_distance,
                        normals: normals.unwrap_or(true),
                        channels: uv_channels,
                        materials: materials.unwrap_or(false),
                    },
                )?;
                return Ok(Some(cache::StageReport::Edit(report)));
            }
            M::Cleanup {
                repair,
                weld,
                dissolve,
                ..
            } => {
                let (clean, stats) = k::cleanup(
                    m,
                    k::CleanupOptions {
                        weld: weld.unwrap_or(true),
                        repair: repair.unwrap_or(true),
                        dissolve: dissolve.unwrap_or(true),
                        preserve_face_ids: !self.part.material_overrides.is_empty(),
                    },
                )?;
                *m = clean;
                return Ok(Some(cache::StageReport::Edit(EditEffect::Cleanup {
                    welded_vertices: stats.welded_vertices,
                    dissolved_edges: stats.dissolved_edges,
                    removed_faces: stats.removed_faces,
                    removed_unused: stats.removed_unused,
                })));
            }
            M::LoopCut {
                edge: [a, b],
                t,
                allow_boundary,
                ..
            } => {
                let cut = k::loop_cut(
                    m,
                    (*a, *b),
                    t.unwrap_or(0.5),
                    allow_boundary.unwrap_or(false),
                )?;
                m.mesh = cut.mesh;
                return Ok(Some(cache::StageReport::Edit(EditEffect::LoopCut {
                    closed: cut.closed,
                    split_faces: cut.split_faces,
                    added_vertices: cut.added_vertices,
                })));
            }
            M::BridgeLoops {
                first,
                second,
                offset,
                reverse,
                material,
                tag,
                ..
            } => {
                *m = k::bridge_loops(
                    m,
                    first,
                    second,
                    *offset as usize,
                    *reverse,
                    material.as_ref(),
                    tag.as_deref(),
                )?;
            }
            M::Bisect {
                point,
                normal,
                space,
                keep,
                cap,
                cap_material,
                coplanar,
                tag,
                ..
            } => {
                let (point, normal) = if *space == Space::World {
                    // A world plane is a covector. Pull it back with M^T, even under nonuniform scale.
                    let world = self.transform.matrix()?;
                    (
                        world.inverse().transform_point3(*point),
                        world.transpose().transform_vector3(*normal),
                    )
                } else {
                    (*point, *normal)
                };
                *m = k::bisect(
                    m,
                    k::Bisect {
                        point,
                        normal,
                        keep_positive: *keep == KeepSide::Positive,
                        keep_coplanar: *coplanar != Some(CoplanarPolicy::Discard),
                        cap: *cap,
                        cap_material: cap_material.as_ref(),
                        tag: tag.as_deref(),
                    },
                )?;
            }
            M::MeshEdit { edits, .. } => {
                for e in edits {
                    self.edit(m, e)?;
                }
            }
            M::SoftMove {
                target,
                translation,
                rotation_xyzw,
                scale,
                pivot,
                radius,
                falloff,
                strength,
                curve,
                distance_metric,
                preserve,
                space,
                ..
            } => {
                let (d, ids) = self.target(m, target)?;
                let seeds = vertices(m, d, &ids)?.into_iter().collect::<Vec<_>>();
                let pivot = pivot
                    .map(|v| {
                        if *space == Some(Space::World) {
                            self.part
                                .transform
                                .matrix()
                                .map(|mat| mat.inverse().transform_point3(v))
                        } else {
                            Ok(v)
                        }
                    })
                    .transpose()?
                    .unwrap_or_else(|| {
                        seeds.iter().map(|i| m.vertices[*i as usize]).sum::<DVec3>()
                            / seeds.len().max(1) as f64
                    });
                let mut delta = translation.unwrap_or_default();
                let mut rot = rotation_xyzw.unwrap_or(DQuat::IDENTITY);
                if *space == Some(Space::World) {
                    let t = self.part.transform;
                    delta = t.matrix()?.inverse().transform_vector3(delta);
                    rot = t.rotation.inverse() * rot * t.rotation;
                }
                m.mesh = k::soft_move_masked(
                    m,
                    &seeds,
                    delta,
                    rot,
                    scale.unwrap_or(DVec3::ONE),
                    pivot,
                    &k::SpatialFalloffMask {
                        shape: k::MaskShape::Sphere {
                            center: pivot,
                            radius: *radius,
                        },
                        falloff: *falloff,
                        curve: fall_curve(*curve),
                        distance: if *distance_metric == DistanceMetric::Euclidean {
                            k::DistanceMode::Euclidean
                        } else {
                            k::DistanceMode::Connected
                        },
                        invert: false,
                        strength: strength.unwrap_or(1.),
                        preserve: locks(preserve)?,
                    },
                )?;
            }
            M::Weld {
                scope,
                distance,
                max_displacement,
                ..
            } => {
                let (out, stats) =
                    k::weld_vertices(m, *distance, *scope == WeldScope::Boundary, true)?;
                if max_displacement.is_some_and(|max| stats.max_displacement > max) {
                    return Err(invalid("weld exceeds displacement limit"));
                }
                if *scope == WeldScope::Selected {
                    let protected = locks(&None)?;
                    if protected
                        .iter()
                        .any(|&i| !out.vertices.contains(&m.vertices[i as usize]))
                    {
                        return Err(invalid("weld affects unselected vertices"));
                    }
                }
                m.mesh = out;
            }
            M::EdgeFinish {
                width: 0.,
                weighted_normals: true,
                ..
            } => {
                m.mesh = k::weighted_normals(m)?;
            }
            M::EdgeFinish {
                width,
                segments,
                clamp_overlap,
                ..
            }
            | M::EdgeCurve {
                width,
                segments,
                clamp_overlap,
                ..
            } => {
                let (selected, profile, weighted, breakup) = match op {
                    M::EdgeFinish {
                        angle_deg,
                        weighted_normals,
                        breakup,
                        ..
                    } => {
                        let mut edges = k::sharp_edges(m, *angle_deg)?;
                        if selection.is_some() {
                            let filter = selected_edges()?;
                            edges.retain(|e| filter.contains(e));
                        }
                        (
                            edges,
                            1.,
                            *weighted_normals,
                            breakup.as_ref().map(|b| k::Breakup {
                                amplitude: b.amplitude,
                                scale: b.scale,
                                seed: b.seed,
                            }),
                        )
                    }
                    M::EdgeCurve { profile, .. } => {
                        let edges = if selection.is_some() {
                            selected_edges()?
                        } else {
                            k::sharp_edges(m, 30.)?
                        };
                        (edges, profile.unwrap_or(0.5), false, None)
                    }
                    _ => unreachable!(),
                };
                let (out, applied) = k::bevel(
                    m,
                    &selected,
                    *width,
                    *segments as usize,
                    profile,
                    breakup,
                    clamp_overlap.unwrap_or(false),
                )?;
                if clamp_overlap.unwrap_or(false) {
                    summary
                        .applied_bevel_widths
                        .insert(format!("{}/{}", self.id, op.id()), applied);
                }
                m.mesh = if weighted {
                    k::weighted_normals(&out)?
                } else {
                    out
                };
            }
            M::UvProject {
                channel,
                method,
                tile_size: size,
                origin,
                axis: a,
                rotate_deg,
                space,
                output,
                ..
            } => {
                if *output == UvOutput::Preview {
                    return Ok(None);
                }
                let world = (*space == Some(Space::World) || *method == UvMethod::WorldTiled)
                    .then(|| self.transform.matrix())
                    .transpose()?;
                let method = match method {
                    UvMethod::Box => k::UvMethod::Box,
                    UvMethod::Spherical => k::UvMethod::Spherical,
                    UvMethod::Planar => k::UvMethod::Planar,
                    UvMethod::Cylindrical => k::UvMethod::Cylindrical,
                    UvMethod::WorldTiled => k::UvMethod::WorldTiled,
                };
                m.mesh = k::uv_project(
                    m,
                    channel,
                    method,
                    tile_size(size.as_ref()),
                    origin.unwrap_or_default(),
                    axis(a),
                    rotate_deg.unwrap_or_default(),
                    world,
                )?;
            }
            M::UvTransform {
                channel,
                scale,
                offset,
                rotate_deg,
                flip_u,
                flip_v,
                pivot,
                ..
            } => {
                let filter =
                    selection.map(|(_, ids)| ids.into_iter().map(|i| i as usize).collect());
                let derived = format!("{channel}.transformed");
                let src = if m
                    .faces
                    .iter()
                    .any(|f| f.corners.iter().any(|c| c.uvs.contains_key(&derived)))
                {
                    &derived
                } else {
                    channel
                };
                m.mesh = k::uv_transform(
                    m,
                    src,
                    scale.unwrap_or(DVec2::ONE),
                    offset.unwrap_or_default(),
                    rotate_deg.unwrap_or_default(),
                    flip_u.unwrap_or(false),
                    flip_v.unwrap_or(false),
                    pivot.unwrap_or_default(),
                    filter.as_ref(),
                )?;
            }
        }
        Ok(None)
    }
}
