use super::*;
use cache::{Cache, Output};
use k::{CsgBackend, Generated};
use polykeel_field::{self as field, SdfNode as Sdf};
use polykeel_mesh::{self as mesh, CornerAttr, PolyFace, ProvenanceRecord, ProvenanceTable};

/// Multiple active cells may put their vertex on the very same grid corner
/// when the isosurface goes through a sample. Use the mesh crate's tolerance
/// before creating polygon faces and preserve the extractor's corner normals.
pub fn field_mesh(
    field: &Sdf,
    method: SurfaceMethod,
    bounds: Aabb3,
    voxel: f64,
    max_cells: u64,
    id: &str,
) -> Result<Generated> {
    let extract = match method {
        SurfaceMethod::SurfaceNets => field::extract_surface_nets,
        SurfaceMethod::DualContouring => field::extract_dual_contouring,
    };
    let mut mesh = extract(field, bounds, voxel, max_cells as usize)?;
    let tolerance = Tolerance::default().at(mesh.compute_aabb().map_or(0., Aabb3::diagonal));
    if mesh.indices.iter().any(|f| {
        let [a, b, c] = f.map(|i| mesh.positions[i as usize]);
        (b - a).cross(c - a).length()
            <= tolerance * a.distance(b).max(b.distance(c)).max(c.distance(a))
    }) {
        let before = mesh.check_manifold_stats()?;
        mesh = k::auto_heal(&mesh, tolerance)?.0;
        if mesh.check_manifold_stats()?.boundary_edges > before.boundary_edges {
            return Err(error(
                DiagnosticCode::DegenerateFace,
                "field repair would open the surface",
            ));
        }
    }
    polygonize(mesh, ProvenanceTable::default(), id)
}
pub fn dependencies(op: &NodeOp) -> Vec<&NodeId> {
    use NodeOp::*;
    match op {
        Extrude { profile, .. }
        | Sweep { profile, .. }
        | CurveShell { profile, .. }
        | Molding { profile, .. } => vec![profile],
        ProfileBoolean { inputs, .. } | Union { inputs, .. } | Intersect { inputs, .. } => {
            inputs.iter().collect()
        }
        Subtract { base, cutters, .. } => std::iter::once(base).chain(cutters).collect(),
        Loft { sections, .. } => sections.iter().filter_map(|s| s.profile.as_ref()).collect(),
        Transform { input, .. }
        | Solidify { input, .. }
        | LinearArray { input, .. }
        | GridArray { input, .. }
        | RadialArray { input, .. }
        | Mirror { input, .. }
        | FieldTransform { input, .. }
        | FieldDisplace { input, .. }
        | ProxyCollider { input, .. } => vec![input],
        FieldBoolean { inputs, .. } => inputs.iter().collect(),
        FieldSurface { field, .. } => vec![field],
        ProjectionCage { low, .. } => vec![low],
        _ => vec![],
    }
}
fn default_curve_steps(path: &CurvePath, twist_deg: Option<f64>) -> usize {
    match path {
        CurvePath::Polyline { points } if twist_deg.unwrap_or_default().abs() <= 1e-6 => {
            points.len().saturating_sub(1).max(1)
        }
        _ => 32,
    }
}
pub fn curve(path: &CurvePath) -> k::CurvePath {
    match path {
        CurvePath::Polyline { points } => k::CurvePath::Polyline(points.clone()),
        CurvePath::CubicBezier { points } => k::CurvePath::CubicBezier(*points),
        CurvePath::CatmullRom {
            points,
            closed,
            tension,
            ..
        } => {
            if !closed.unwrap_or(false) && tension.is_none() {
                return k::CurvePath::CatmullRom(points.clone());
            }
            let mut p = points.clone();
            if closed.unwrap_or(false) {
                p.push(p[0]);
            }
            let mut out = vec![];
            let scale = (1. - tension.unwrap_or_default()) / 6.;
            for (i, w) in p.windows(2).enumerate() {
                let [a, b] = [w[0], w[1]];
                let prev = if i > 0 {
                    p[i - 1]
                } else if closed.unwrap_or(false) {
                    p[p.len() - 2]
                } else {
                    2. * a - b
                };
                let next = p.get(i + 2).copied().unwrap_or_else(|| {
                    if closed.unwrap_or(false) {
                        p[1]
                    } else {
                        2. * b - a
                    }
                });
                let (u, v) = (a + scale * (b - prev), b - scale * (next - a));
                for j in 0..12 {
                    let t = j as f64 / 12.;
                    let s = 1. - t;
                    out.push(
                        s * s * s * a + 3. * t * s * s * u + 3. * s * t * t * v + t * t * t * b,
                    );
                }
            }
            out.extend(p.last());
            k::CurvePath::Polyline(out)
        }
    }
}
fn caps(c: Option<Caps>) -> k::Caps {
    match c.unwrap_or(Caps::Both) {
        Caps::Both => k::Caps::Both,
        Caps::None => k::Caps::None,
        Caps::Start => k::Caps::Start,
        Caps::End => k::Caps::End,
    }
}
fn frame(f: CurveFrame) -> k::FrameMode {
    match f {
        CurveFrame::Upright => k::FrameMode::Upright,
        CurveFrame::Bishop => k::FrameMode::Bishop,
    }
}
pub fn record(id: &str, tags: Vec<String>) -> Result<ProvenanceRecord> {
    Ok(ProvenanceRecord {
        owner: PartId::new(id)?,
        origin: FeatureId::new(id)?,
        operation: id.to_owned(),
        role: "surface".into(),
        tags,
        mapping_quality: mesh::MappingQuality::Exact,
        mapping_shape: mesh::MappingShape::OneToOne,
    })
}
pub fn polygonize(t: TriMesh, mut table: ProvenanceTable, id: &str) -> Result<Generated> {
    t.validate()?;
    let fallback = table.intern(record(id, vec![])?)?;
    let mut faces = Vec::with_capacity(t.indices.len());
    let default = MaterialSlotId::new("default")?;
    for (i, idx) in t.indices.iter().enumerate() {
        let corners =
            if t.corner_normals.is_empty() && t.corner_uvs.is_empty() && t.corner_colors.is_empty()
            {
                vec![]
            } else {
                (3 * i..3 * i + 3)
                    .map(|j| CornerAttr {
                        normal: t.corner_normals.get(j).copied(),
                        color: t.corner_colors.get(j).copied(),
                        uvs: t
                            .corner_uvs
                            .iter()
                            .map(|(key, uv)| (key.clone(), uv[j]))
                            .collect(),
                    })
                    .collect()
            };
        faces.push(PolyFace {
            vertices: idx.to_vec(),
            corners,
            material_slot: t.face_materials.get(i).unwrap_or(&default).clone(),
            face_group: t.face_groups.get(i).cloned().flatten(),
            provenance: t
                .face_provenance
                .get(i)
                .copied()
                .filter(|p| table.get(*p).is_some())
                .unwrap_or(fallback),
        });
    }
    Ok(Generated {
        mesh: PolyMesh {
            vertices: t.positions,
            faces,
            ..Default::default()
        },
        provenance: table,
        ..Default::default()
    })
}
fn orient(
    mut m: Generated,
    from: DVec3,
    axis: Option<DVec3>,
    center: Option<DVec3>,
) -> Result<Generated> {
    let rot = DQuat::from_rotation_arc(
        from,
        axis.unwrap_or(from)
            .try_normalize()
            .ok_or_else(|| invalid("invalid axis"))?,
    );
    for p in &mut m.mesh.vertices {
        *p = rot * *p + center.unwrap_or_default();
    }
    Ok(m)
}
fn append(out: &mut Generated, src: &Generated, t: Transform3) -> Result<()> {
    if out.vertices.len().saturating_add(src.vertices.len()) > 4_000_000
        || out.faces.len().saturating_add(src.faces.len()) > 4_000_000
    {
        return Err(error(
            DiagnosticCode::ResourceBudgetExceeded,
            "array exceeds mesh budget",
        ));
    }
    let base = out.vertices.len() as u32;
    let mat = t.matrix()?;
    out.mesh
        .vertices
        .extend(src.vertices.iter().map(|&p| mat.transform_point3(p)));
    let remap = src
        .provenance
        .records()
        .iter()
        .map(|r| out.provenance.intern(r.clone()))
        .collect::<Result<Vec<_>>>()?;
    for mut f in src.faces.iter().cloned() {
        for v in &mut f.vertices {
            *v += base;
        }
        for c in &mut f.corners {
            c.normal = c.normal.map(|n| t.rotation * n);
        }
        f.provenance = remap[f.provenance.0 as usize];
        out.mesh.faces.push(f);
    }
    for (&v, p) in &src.vertex_provenance {
        out.vertex_provenance.insert(v + base, remap[p.0 as usize]);
    }
    for (&(a, b), &w) in &src.edge_creases {
        out.mesh.edge_creases.insert((a + base, b + base), w);
    }
    out.mesh
        .hard_edges
        .extend(src.hard_edges.iter().map(|(a, b)| (a + base, b + base)));
    out.mesh
        .uv_seams
        .extend(src.uv_seams.iter().map(|(a, b)| (a + base, b + base)));
    Ok(())
}
fn array(m: &Generated, ts: Vec<Transform3>) -> Result<Generated> {
    let mut out = Generated::default();
    for t in ts {
        append(&mut out, m, t)?;
    }
    Ok(out)
}
fn csg<'a>(
    doc: &SceneDocument,
    cache: &Cache,
    op: k::CsgOp,
    ids: impl Iterator<Item = &'a NodeId>,
    tag: Option<&str>,
) -> Result<Generated> {
    let ids: Vec<_> = ids.collect();
    let inputs = ids
        .iter()
        .map(|id| {
            let g = cache.mesh(id)?;
            Ok((k::surface_trimesh(g)?, &g.provenance))
        })
        .collect::<Result<Vec<_>>>()?;
    let args = inputs
        .iter()
        .map(|(t, p)| k::CsgInput {
            mesh: t,
            provenance: Some(p),
        })
        .collect::<Vec<_>>();
    let mut out = k::RustManifoldCsg.evaluate(op, &args, tag, &CancelToken::new())?;
    // A primitive's role alone cannot distinguish two cutters of the same kind.
    // Resolve the backend's input slots before interning the scene records.
    let mut table = ProvenanceTable::default();
    let mut remap = BTreeMap::new();
    for (key, &(slot, _)) in out.mesh.face_provenance.iter_mut().zip(&out.sources) {
        if let Some(&mapped) = remap.get(&(slot, *key)) {
            *key = mapped;
            continue;
        }
        let mut record = out
            .provenance
            .get(*key)
            .cloned()
            .ok_or_else(|| invalid("missing CSG source"))?;
        // Keep the original feature and Boolean operation. Retain the IDs
        // through successive Booleans, including the unplaced tool definition.
        let mut source = ids[slot];
        loop {
            record.tags.push(format!("generated_by:{source}"));
            let NodeOp::Transform { input, .. } = &doc.nodes[source] else {
                break;
            };
            source = input;
        }
        if op == k::CsgOp::Subtract && slot != 0 {
            record.tags.retain(|t| !t.starts_with("cut_tag:"));
            if let Some(tag) = tag {
                record.tags.push(format!("cut_tag:{tag}"));
            }
        }
        let mapped = table.intern(record)?;
        remap.insert((slot, *key), mapped);
        *key = mapped;
    }
    polygonize(out.mesh, table, "csg")
}
fn need<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| invalid("missing field parameter"))
}
pub fn generate(
    id: &NodeId,
    op: &NodeOp,
    cache: &Cache,
    doc: &SceneDocument,
    base: &Path,
) -> Result<Output> {
    use NodeOp::*;
    let tags = BTreeMap::new();
    let tri = |id: &NodeId| k::surface_trimesh(cache.mesh(id)?);
    let surface = |mesh| polygonize(mesh, ProvenanceTable::default(), id.as_str());
    let g = match op {
        Box {
            min, size, chamfer, ..
        } => k::make_box(*min, *size, chamfer.unwrap_or_default())?,
        Cylinder {
            center,
            axis,
            radius,
            height,
            segments,
            ..
        } => k::make_cylinder(*center, *axis, *radius, *height, *segments as usize)?,
        Cone {
            center,
            axis,
            bottom_radius,
            top_radius,
            height,
            segments,
            ..
        } => k::make_cone(
            center.unwrap_or_default(),
            axis.unwrap_or(DVec3::Y),
            *bottom_radius,
            *top_radius,
            *height,
            *segments as usize,
        )?,
        Sphere {
            center,
            radius,
            segments,
            rings,
            ..
        } => k::make_sphere(
            *center,
            *radius,
            segments.unwrap_or(32) as usize,
            rings.unwrap_or(16) as usize,
        )?,
        Icosphere {
            center,
            radius,
            subdivisions,
            ..
        } => k::make_icosphere(center.unwrap_or_default(), *radius, *subdivisions as usize)?,
        Capsule {
            center,
            axis,
            radius,
            height,
            segments,
            rings,
            ..
        } => k::make_capsule(
            center.unwrap_or_default(),
            axis.unwrap_or(DVec3::Y),
            *radius,
            *height,
            *segments as usize,
            *rings as usize,
        )?,
        Torus {
            center,
            axis,
            major_radius,
            minor_radius,
            major_segments,
            minor_segments,
            ..
        } => k::make_torus(
            center.unwrap_or_default(),
            axis.unwrap_or(DVec3::Y),
            *major_radius,
            *minor_radius,
            *major_segments as usize,
            *minor_segments as usize,
        )?,
        Prism {
            center,
            axis,
            sides,
            radius,
            height,
            ..
        } => orient(
            k::make_prism(*sides as usize, *radius, *height)?,
            DVec3::Y,
            *axis,
            *center,
        )?,
        Tube {
            path,
            outer_radius,
            inner_radius,
            segments,
            ..
        } => k::make_tube(
            &curve(path),
            *outer_radius,
            inner_radius.unwrap_or_default(),
            *segments as usize,
            default_curve_steps(path, None),
            0.,
        )?,
        Arch {
            width,
            height,
            depth,
            arch_height,
            segments,
            style,
            ..
        } => k::make_arch_styled(
            *width,
            *height,
            *depth,
            arch_height.unwrap_or((width / 2.).min(*height)),
            *segments as usize,
            match style.unwrap_or(ArchStyle::Round) {
                ArchStyle::Round => k::ArchStyle::Round,
                ArchStyle::Pointed => k::ArchStyle::Pointed,
                ArchStyle::Ogee => k::ArchStyle::Ogee,
            },
        )?,
        Grid {
            size,
            subdivisions_x,
            subdivisions_y,
            normal,
            center,
            ..
        } => orient(
            k::make_grid(*size, *subdivisions_x as usize, *subdivisions_y as usize)?,
            DVec3::Z,
            *normal,
            *center,
        )?,
        Plane {
            center,
            normal,
            size,
            up_hint,
            ..
        } => {
            let n = normal.unwrap_or(DVec3::Y).normalize();
            let mut m = k::make_plane(*center, *size, n)?;
            if let Some(up) = up_hint {
                let x = up
                    .cross(n)
                    .try_normalize()
                    .ok_or_else(|| invalid("plane up parallel to normal"))?;
                let y = n.cross(x);
                for (p, v) in m
                    .mesh
                    .vertices
                    .iter_mut()
                    .zip(k::make_grid(*size, 1, 1)?.vertices.iter())
                {
                    *p = *center + x * v.x + y * v.y;
                }
            }
            m
        }
        Disk {
            center,
            radius,
            normal,
            segments,
            ..
        } => k::make_disk(
            center.unwrap_or_default(),
            *radius,
            *normal,
            *segments as usize,
        )?,
        Profile {
            outer,
            holes,
            bevel,
            offset,
            fillet_radius,
            ..
        } => {
            let p = Profile2D::new(
                outer.clone(),
                holes.iter().flatten().map(|h| h.points.clone()).collect(),
            )?;
            let mut profiles = k::profile_offset(&p, offset.unwrap_or_default())?;
            if profiles.is_empty() {
                return Err(invalid("offset consumed profile"));
            }
            if let Some(radius) = fillet_radius.or(*bevel).filter(|x| *x > 0.) {
                for p in &mut profiles {
                    *p = k::profile_fillet(p, radius, 4)?;
                }
            }
            return Ok(Output::Profiles(profiles));
        }
        ProfileBoolean { mode, inputs, .. } => {
            let mut it = inputs.iter();
            let mut result = cache
                .profiles(it.next().ok_or_else(|| invalid("empty Boolean"))?)?
                .to_vec();
            for next in it {
                let rhs = cache.profiles(next)?;
                match mode {
                    BooleanMode::Intersect => {
                        let mut pieces = vec![];
                        for a in &result {
                            for b in rhs {
                                pieces.extend(k::profile_boolean(
                                    k::ProfileOp::Intersection,
                                    a,
                                    b,
                                )?);
                            }
                        }
                        result = pieces;
                    }
                    BooleanMode::Subtract => {
                        for b in rhs {
                            let mut pieces = vec![];
                            for a in result {
                                pieces.extend(k::profile_boolean(k::ProfileOp::Difference, &a, b)?);
                            }
                            result = pieces;
                        }
                    }
                    BooleanMode::Union => {
                        for b in rhs {
                            let mut merged = b.clone();
                            let mut pieces = vec![];
                            for a in result {
                                let mut union =
                                    k::profile_boolean(k::ProfileOp::Union, &a, &merged)?;
                                if union.len() == 1 {
                                    merged = union.remove(0)
                                } else {
                                    pieces.push(a)
                                }
                            }
                            pieces.push(merged);
                            result = pieces;
                        }
                    }
                }
            }
            return Ok(Output::Profiles(result));
        }
        Extrude {
            profile,
            depth,
            direction,
            caps: c,
            chamfer,
            tags_by_role,
            ..
        } => {
            let mut out = Generated::default();
            for p in cache.profiles(profile)? {
                let m = k::extrude_profile(
                    p,
                    *depth,
                    direction.unwrap_or(DVec3::Z),
                    caps(*c),
                    chamfer.unwrap_or_default(),
                    tags_by_role.as_ref().unwrap_or(&tags),
                )?;
                append(&mut out, &m, Transform3::default())?;
            }
            out
        }
        Lathe {
            profile_rh,
            axis,
            angle_deg,
            segments,
            mode,
            caps: c,
            tags_by_role,
            ..
        } => k::lathe(
            profile_rh,
            axis.unwrap_or(DVec3::Y),
            *angle_deg,
            *segments as usize,
            *mode == LatheMode::Solid,
            caps(*c),
            tags_by_role.as_ref().unwrap_or(&tags),
        )?,
        Sweep {
            profile,
            path,
            up_hint,
            segments,
            caps: c,
            miter_limit,
            ..
        } => k::sweep_with_miter_limit(
            cache.profile(profile)?,
            &curve(path),
            k::FrameMode::Bishop,
            up_hint.unwrap_or(DVec3::Y),
            segments.map_or_else(|| default_curve_steps(path, None), |n| n as usize),
            caps(*c),
            miter_limit.unwrap_or(4.),
        )?,
        Loft {
            sections,
            closed_v,
            caps: c,
            tags_by_role,
            ..
        } => {
            let rings = sections
                .iter()
                .map(|s| {
                    let m = s.transform.matrix()?;
                    if let Some(pole) = s.pole {
                        return Ok(vec![m.transform_point3(pole)]);
                    }
                    let p = cache.profile(need(s.profile.as_ref())?)?;
                    if !p.holes.is_empty() {
                        return Err(invalid("loft sections require simple rings"));
                    }
                    Ok(p.outer
                        .iter()
                        .map(|v| m.transform_point3(v.extend(0.)))
                        .collect::<Vec<_>>())
                })
                .collect::<Result<Vec<_>>>()?;
            let closed = closed_v.unwrap_or(false);
            let mut loft = k::loft(
                &rings,
                true,
                closed,
                if closed { k::Caps::None } else { caps(*c) },
            )?;
            if let Some(tags) = tags_by_role {
                let mut table = ProvenanceTable::default();
                for mut r in loft.provenance.records().iter().cloned() {
                    if let Some(t) = tags.get(&r.role) {
                        r.tags = t.clone();
                    }
                    table.intern(r)?;
                }
                loft.provenance = table;
            }
            loft
        }
        Rope {
            path,
            radius,
            segments,
            twist_deg,
            ..
        } => k::make_rope(
            &curve(path),
            *radius,
            *segments as usize,
            default_curve_steps(path, *twist_deg),
            twist_deg.unwrap_or_default(),
        )?,
        Ribbon {
            path,
            width,
            thickness,
            twist_deg,
            up_hint,
            ..
        } => k::make_ribbon(
            &curve(path),
            *width,
            thickness.unwrap_or_default(),
            up_hint.unwrap_or(DVec3::Y),
            default_curve_steps(path, *twist_deg),
            twist_deg.unwrap_or_default(),
        )?,
        CurveWall {
            path,
            height,
            thickness,
            frame,
            ..
        } => {
            let steps = default_curve_steps(path, None);
            if *frame == CurveFrame::Upright {
                k::make_curve_wall(&curve(path), *height, *thickness, steps)?
            } else {
                let w = thickness / 2.;
                let h = *height;
                let p = Profile2D::new(
                    vec![
                        DVec2::new(-w, 0.),
                        DVec2::new(w, 0.),
                        DVec2::new(w, h),
                        DVec2::new(-w, h),
                    ],
                    vec![],
                )?;
                k::sweep(
                    &p,
                    &curve(path),
                    k::FrameMode::Bishop,
                    DVec3::Y,
                    steps,
                    k::Caps::Both,
                )?
            }
        }
        CurveShell {
            path,
            profile,
            thickness,
            offset,
            ..
        } => k::make_curve_shell(
            cache.profile(profile)?,
            &curve(path),
            *thickness,
            offset.unwrap_or_default(),
            default_curve_steps(path, None),
        )?,
        Molding {
            path,
            profile,
            frame: f,
            ..
        } => k::make_molding(
            cache.profile(profile)?,
            &curve(path),
            frame(f.unwrap_or(CurveFrame::Bishop)),
            default_curve_steps(path, None),
        )?,
        Transform {
            input, transform, ..
        } => k::transform(cache.mesh(input)?, *transform)?,
        Solidify {
            input,
            mode,
            thickness,
            offset,
            fill_rim,
            ..
        } => {
            let m = cache.mesh(input)?;
            Generated {
                mesh: k::solidify(
                    m,
                    match mode {
                        SolidifyMode::Planar => k::SolidifyMode::Planar,
                        SolidifyMode::Shell => k::SolidifyMode::Shell,
                    },
                    *thickness,
                    *offset,
                    *fill_rim,
                )?,
                provenance: m.provenance.clone(),
                ..Default::default()
            }
        }
        LinearArray {
            input, count, step, ..
        } => array(cache.mesh(input)?, k::linear_array(*count as usize, *step)?)?,
        GridArray {
            input, count, step, ..
        } => array(
            cache.mesh(input)?,
            k::grid_array(count.map(|n| n as usize), *step)?,
        )?,
        RadialArray {
            input,
            center,
            axis,
            count,
            angle_deg,
            include_end,
            ..
        } => array(
            cache.mesh(input)?,
            k::radial_array(*center, *axis, *count as usize, *angle_deg, *include_end)?,
        )?,
        Mirror {
            input,
            point,
            normal,
            merge,
            ..
        } => {
            let m = cache.mesh(input)?;
            Generated {
                mesh: k::mirror(m, *point, *normal, merge.unwrap_or(false))?,
                provenance: m.provenance.clone(),
                ..Default::default()
            }
        }
        Union { inputs, .. } => csg(doc, cache, k::CsgOp::Union, inputs.iter(), None)?,
        Intersect { inputs, .. } => csg(doc, cache, k::CsgOp::Intersect, inputs.iter(), None)?,
        Subtract {
            base,
            cutters,
            cut_tag,
            ..
        } => csg(
            doc,
            cache,
            k::CsgOp::Subtract,
            std::iter::once(base).chain(cutters),
            cut_tag.as_deref(),
        )?,
        PolyBuild {
            vertices,
            faces,
            face_tags,
            ..
        } => k::poly_build(vertices, faces, face_tags.as_deref().unwrap_or_default())?,
        FieldPrimitive {
            shape,
            center,
            radius,
            start,
            end,
            min,
            size,
            axis,
            major_radius,
            minor_radius,
            radii,
            height,
            bottom_radius,
            top_radius,
            normal,
            offset,
            amplitude,
            frequency,
            octaves,
            seed,
            ..
        } => {
            let center = center.unwrap_or_default();
            let f = match shape {
                FieldShape::Sphere => Sdf::Sphere {
                    center,
                    radius: need(*radius)?,
                },
                FieldShape::Capsule => Sdf::Capsule {
                    start: need(*start)?,
                    end: need(*end)?,
                    radius: need(*radius)?,
                },
                FieldShape::Box => Sdf::Box {
                    min: need(*min)?,
                    size: need(*size)?,
                },
                FieldShape::RoundedBox => Sdf::RoundedBox {
                    min: need(*min)?,
                    size: need(*size)?,
                    radius: need(*radius)?,
                },
                FieldShape::Cylinder => Sdf::Cylinder {
                    center,
                    axis: need(*axis)?,
                    radius: need(*radius)?,
                    height: need(*height)?,
                },
                FieldShape::Ellipsoid => Sdf::Ellipsoid {
                    center,
                    radii: need(radii.as_deref().copied())?,
                },
                FieldShape::Cone => Sdf::Cone {
                    center,
                    axis: need(*axis)?,
                    bottom_radius: need(*bottom_radius)?,
                    top_radius: need(*top_radius)?,
                    height: need(*height)?,
                },
                FieldShape::Plane => Sdf::Plane {
                    normal: need(normal.as_deref().copied())?,
                    offset: need(*offset)?,
                },
                FieldShape::HeightNoise => Sdf::HeightNoise {
                    height: need(*height)?,
                    amplitude: need(*amplitude)?,
                    freq: need(*frequency)?,
                    octaves: need(*octaves)?,
                    seed: need(*seed)?,
                },
                FieldShape::Torus => Sdf::Torus {
                    center,
                    axis: axis.unwrap_or(DVec3::Y),
                    major_radius: need(*major_radius)?,
                    minor_radius: need(*minor_radius)?,
                },
            };
            f.validate()?;
            return Ok(Output::Field(f));
        }
        FieldTransform {
            input, transform, ..
        } => {
            let f = Sdf::Transform {
                inv_mat: transform.matrix()?.inverse(),
                scale_bound: transform.scale.abs().min_element(),
                child: cache.field(input)?.clone().into(),
            };
            f.validate()?;
            return Ok(Output::Field(f));
        }
        FieldDisplace {
            input,
            amplitude,
            frequency,
            octaves,
            seed,
            ..
        } => {
            return Ok(Output::Field(Sdf::NoiseDisplace {
                amplitude: *amplitude,
                freq: *frequency,
                octaves: *octaves,
                seed: *seed,
                child: cache.field(input)?.clone().into(),
            }));
        }
        FieldBoolean {
            mode, inputs, k, ..
        } => {
            let a = cache.field(&inputs[0])?.clone().into();
            let b = cache.field(&inputs[1])?.clone().into();
            return Ok(Output::Field(match mode {
                FieldMode::Union => Sdf::Union(a, b),
                FieldMode::Difference => Sdf::Difference(a, b),
                FieldMode::Intersection => Sdf::Intersection(a, b),
                FieldMode::SmoothUnion => Sdf::SmoothUnion { k: need(*k)?, a, b },
                FieldMode::SmoothDifference => Sdf::SmoothDifference { k: need(*k)?, a, b },
                FieldMode::SmoothIntersection => Sdf::SmoothIntersection { k: need(*k)?, a, b },
            }));
        }
        FieldSurface {
            field,
            method,
            voxel_size,
            bounds,
            max_cells,
            mask,
            ..
        } => {
            let mut m = field_mesh(
                cache.field(field)?,
                *method,
                *bounds,
                *voxel_size,
                *max_cells,
                id.as_str(),
            )?;
            if let Some(mask) = mask {
                let w = modifiers::falloff(mask, Transform3::default())?.weights(&m)?;
                m.mesh
                    .faces
                    .retain(|f| f.vertices.iter().any(|v| w[*v as usize] > 0.));
            }
            m
        }
        ProjectDecal {
            target_parts,
            volume,
            normal_offset,
            ..
        } => {
            let targets = target_parts
                .iter()
                .map(|p| {
                    let (_, s) = cache
                        .parts
                        .get(p)
                        .ok_or_else(|| invalid("missing decal receiver"))?;
                    s.mesh.transformed(s.placed.transform)
                })
                .collect::<Result<Vec<_>>>()?;
            let mat = DMat4::from_rotation_translation(
                volume.rotation_xyzw.unwrap_or(DQuat::IDENTITY),
                volume.center,
            );
            surface(k::project_decal(
                &targets.iter().collect::<Vec<_>>(),
                mat,
                volume.size,
                *normal_offset,
            )?)?
        }
        ProxyCollider { input, kind, .. } => surface(k::make_proxy_collider(
            &tri(input)?,
            match kind {
                ColliderKind::Bounds => k::ProxyKind::Bounds,
                ColliderKind::Box => k::ProxyKind::Box,
                ColliderKind::Capsule => k::ProxyKind::Capsule,
                ColliderKind::Sphere => k::ProxyKind::Sphere,
                ColliderKind::ConvexHull => k::ProxyKind::ConvexHull,
            },
        )?)?,
        ProjectionCage {
            low,
            offset,
            region_offsets,
            ..
        } => {
            let mut m = (**cache.mesh(low)?).clone();
            let part = doc
                .parts
                .iter()
                .find(|(_, p)| p.geometry == *low)
                .map(|(id, _)| id.clone())
                .unwrap_or(PartId::new(low.as_str())?);
            modifiers::cage(
                &mut m,
                &part,
                low,
                Transform3::default(),
                *offset,
                region_offsets.as_deref().unwrap_or_default(),
            )?;
            m
        }
        ImportMesh {
            resource: r,
            fit,
            orientation,
            pivot,
            pivot_anchor,
            repair,
            budget,
            ..
        } => {
            let path = base.join(&resource(doc, r)?.uri);
            let opts = io::ImportOptions {
                orientation: orientation.clone(),
                fit: fit.clone(),
                pivot: pivot.clone(),
                pivot_anchor_pos: pivot_anchor
                    .as_ref()
                    .and_then(|anchor| {
                        doc.parts
                            .values()
                            .find(|p| p.geometry == *id)
                            .and_then(|p| p.anchors.get(anchor))
                    })
                    .and_then(|a| {
                        if let AnchorDef::Pose(p) = a {
                            Some(p.position)
                        } else {
                            None
                        }
                    }),
            };
            let mut t = if path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("obj"))
            {
                io::import_obj(&path)?.normalized(&opts)?
            } else {
                io::import_gltf(&path, Some(&opts))?
            }
            .mesh;
            if budget
                .max_vertices
                .is_some_and(|n| t.positions.len() as u64 > n)
                || budget
                    .max_triangles
                    .is_some_and(|n| t.indices.len() as u64 > n)
            {
                return Err(error(
                    DiagnosticCode::ResourceBudgetExceeded,
                    "mesh import budget",
                ));
            }
            if repair.weld == Some(true) || repair.remove_degenerate == Some(true) {
                t = k::auto_heal(&t, 1e-6)?.0;
            }
            if repair.fill_holes == Some(true) && t.check_manifold_stats()?.boundary_edges > 0 {
                return Err(invalid("open boundaries remain after import"));
            }
            let mut g = surface(t)?;
            if repair.recompute_normals == Some(true) {
                g.compute_vertex_normals()?;
            }
            g
        }
        Checkpoint { .. } => checkpoint::decode(doc, base, op)?.0,
    };
    Ok(Output::Mesh(Arc::new(g)))
}
