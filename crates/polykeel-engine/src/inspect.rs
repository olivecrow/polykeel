use super::*;
use polykeel_render as r;
#[derive(Clone, Debug, Default, Serialize)]
pub struct InspectResult {
    pub revision: Revision,
    pub review_revision: ReviewRevision,
    pub artifacts: Vec<ArtifactRef>,
    pub paths: Vec<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub samples: u32,
    pub reused_images: usize,
    pub backend: String,
    pub adapter: String,
    pub cameras: Vec<r::CameraSnapshot>,
    pub drawn_instances: Vec<String>,
    pub warnings: Vec<String>,
}
fn preset(req: &InspectRequest) -> Result<r::CapturePreset> {
    use r::CapturePreset as P;
    let p = match req.preset.unwrap_or(CapturePreset::Quick384) {
        CapturePreset::Quick384 => P::Quick384,
        CapturePreset::Vision512 => P::Vision512,
        CapturePreset::Detail768 => P::Detail768,
        CapturePreset::Review1024 => P::Review1024,
        CapturePreset::Showcase1080 => P::Showcase1080,
        CapturePreset::Sheet4 => P::Sheet4,
        CapturePreset::Custom => P::Custom(0, 0),
    };
    let (w, h) = match req.size {
        Some(CaptureSize::Square(n)) => (n, n),
        Some(CaptureSize::Rect([w, h])) => (w, h),
        None => p.dimensions(),
    };
    if (w, h) == p.dimensions() {
        Ok(p)
    } else if p == P::Sheet4 {
        Err(invalid("renderer requires 1024px sheet4"))
    } else {
        Ok(P::Custom(w, h))
    }
}
fn config(req: &InspectRequest, view: &str) -> Result<r::RenderConfig> {
    use r::{CameraDirection as D, RenderMode as M, RenderStyle as S};
    let style = match req.style.unwrap_or(CaptureStyle::SimpleLit) {
        CaptureStyle::Wireframe => S::Wireframe,
        CaptureStyle::SimpleLit => S::SimpleLit,
        CaptureStyle::LitWire => S::LitWire,
        CaptureStyle::TexturedLit => S::TexturedLit,
        CaptureStyle::TexturedWire => S::TexturedWire,
    };
    let mode = match req.mode.unwrap_or(InspectMode::Clay) {
        InspectMode::Clay => M::Clay,
        InspectMode::ControlCage => M::ControlCage,
        InspectMode::MaterialPreview => M::MaterialPreview,
        InspectMode::Wireframe => M::Wireframe,
        InspectMode::FaceNormal => M::FaceNormal,
        InspectMode::PartId => M::PartId,
        InspectMode::Depth => M::Depth,
        InspectMode::XRay => M::XRay,
        InspectMode::CreaseMask => M::CreaseMask,
        InspectMode::HardEdge => M::HardEdge,
        InspectMode::ErrorOverlay => M::ErrorOverlay,
    };
    let mut wire = r::WireConfig::default();
    wire.width_px = req.wire_width.map_or(wire.width_px, |v| v as f32);
    wire.opacity = req.wire_opacity.map_or(wire.opacity, |v| v as f32);
    wire.scope = match req.wire_scope.unwrap_or(WireScope::Polygon) {
        WireScope::Polygon => r::WireScope::Polygon,
        WireScope::Triangle => r::WireScope::Triangle,
        WireScope::Selected => r::WireScope::Selected,
    };
    if let Some(color) = &req.wire_color {
        wire.color = match color {
            WireColor::Rgba(v) => v.map(|c| c as f32),
            WireColor::Hex(s) => {
                let hex = s.trim_start_matches('#');
                if !matches!(hex.len(), 6 | 8) || !hex.is_ascii() {
                    return Err(invalid("invalid wire color"));
                }
                let mut out = [1.; 4];
                for (i, c) in hex.as_bytes().chunks_exact(2).enumerate() {
                    out[i] = u8::from_str_radix(std::str::from_utf8(c).map_err(invalid)?, 16)
                        .map_err(invalid)? as f32
                        / 255.;
                }
                out
            }
        }
    }
    let direction = if view.is_empty() {
        match &req.direction {
            Some(CaptureDirection::Vector(v)) => D::Custom(*v),
            Some(CaptureDirection::View(v)) => direction(&name(v))?,
            None => D::IsoFR,
        }
    } else {
        direction(view)?
    };
    let camera = r::CameraSpec {
        direction,
        distance: match req.distance {
            Some(ViewDistance::Metres(n)) => Some(n),
            _ => None,
        },
        projection: match req.projection {
            Some(Projection::Perspective) => r::Projection::Perspective,
            Some(Projection::Orthographic) => r::Projection::Orthographic,
            None => r::Projection::Auto,
        },
        fov_deg: req.fov_deg.unwrap_or(40.),
        ortho_height: req.ortho_height,
        padding: req.padding.unwrap_or(0.12),
        locked: None,
    };
    Ok(r::RenderConfig {
        target: req.look_at,
        preset: preset(req)?,
        style,
        mode,
        wire,
        camera,
        ..Default::default()
    })
}
pub(crate) fn direction(view: &str) -> Result<r::CameraDirection> {
    use r::CameraDirection::*;
    Ok(match view {
        "front" => Front,
        "back" => Back,
        "right" => Right,
        "left" => Left,
        "top" => Top,
        "bottom" => Bottom,
        "iso_fr" | "perspective" => IsoFR,
        "iso_fl" => IsoFL,
        "iso_br" => IsoBR,
        "iso_bl" => IsoBL,
        _ => return Err(invalid(format!("unknown view {view}"))),
    })
}
pub(crate) fn render_material(m: &MaterialDef) -> r::RenderMaterial {
    let path = |slot| {
        m.textures
            .get(&slot)
            .and_then(|t| t.uri.as_ref())
            .map(PathBuf::from)
    };
    r::RenderMaterial {
        base_color: m.base_color.unwrap_or([1.; 4]).map(|v| v as f32),
        metallic: m
            .metallic
            .unwrap_or(if m.textures.contains_key(&TextureSlot::Metallic) {
                1.
            } else {
                0.
            }) as f32,
        roughness: m.roughness.unwrap_or(0.47) as f32,
        emissive: m.emissive.unwrap_or_default().as_vec3().to_array(),
        albedo_texture: path(TextureSlot::Albedo),
        normal_texture: path(TextureSlot::Normal),
        roughness_texture: path(TextureSlot::Roughness),
        metallic_texture: path(TextureSlot::Metallic),
        ao_texture: path(TextureSlot::Ao),
        preview_projection: match m.preview_projection {
            None => r::PreviewProjection::None,
            Some(PreviewProjection::LocalBox) => r::PreviewProjection::LocalBox,
            Some(PreviewProjection::WorldBox) => r::PreviewProjection::WorldBox,
        },
        preview_tile_size: tile_size(m.preview_tile_size.as_ref()).as_vec2().to_array(),
        ..Default::default()
    }
}
fn targets(snapshot: &Snapshot, req: &InspectRequest) -> Result<Vec<Selection>> {
    let world = &snapshot.world;
    use CaptureTarget as T;
    let whole = |id: &str| -> Result<Selection> {
        let p = world.part(id)?;
        Ok(Selection {
            part: id.into(),
            domain: SelectorDomain::Part,
            indices: vec![0],
            edge_stats: None,
            snapshot_hash: p.snapshot_hash,
        })
    };
    let mut hits = vec![];
    match &req.target {
        T::Path(path) => hits.push(whole(path)?),
        T::Paths(paths) => {
            for path in paths {
                hits.push(whole(path)?);
            }
        }
        T::Parts(ids) => {
            for id in ids {
                hits.push(whole(id.as_str())?)
            }
        }
        T::Selector(ast) => hits = selector::select(world, ast)?,
        T::Bounds(b) => {
            for (id, p) in &world.parts {
                if spatial::overlaps(*b, p.placed.world_aabb) {
                    hits.push(whole(id)?);
                }
            }
        }
        T::Tag { tag } => {
            for (id, p) in &world.parts {
                if p.placed.tags.contains(tag) {
                    hits.push(whole(id)?);
                }
            }
        }
        T::Feature { feature } => {
            for (id, p) in &world.parts {
                if let Ok((domain, indices)) = selector::indexed_snapshot(
                    &p.selection_mesh,
                    &p.evaluated.provenance,
                    &SnapshotElement::Feature(FeatureId::new(feature)?),
                ) {
                    hits.push(Selection {
                        domain,
                        indices,
                        ..whole(id)?
                    });
                }
            }
        }
        T::Anchor(a) => {
            let p = world.part(a.part.as_str())?;
            p.placed.world_anchor(Some(&a.anchor))?;
            hits.push(whole(a.part.as_str())?);
        }
        T::Diagnostic { diagnostic } => {
            for d in &snapshot.diagnostics {
                if d.diagnostic_id.as_ref() == Some(diagnostic) {
                    for p in &d.parts {
                        hits.push(whole(p.as_str())?);
                    }
                }
            }
        }
        T::Snapshot(s) => {
            let (path, p) = world.resolve(&s.part, s.instance.as_ref())?;
            let mut selection = whole(&path)?;
            if let Some(e) = &s.element {
                (selection.domain, selection.indices) =
                    selector::indexed_snapshot(&p.selection_mesh, &p.evaluated.provenance, e)?;
            }
            hits.push(selection);
        }
        T::Element(e) => {
            let (path, p) = world.resolve(&e.part, e.instance.as_ref())?;
            let domain = selector::domain(e.kind);
            e.validate_snapshot(
                snapshot.revision,
                p.snapshot_hash,
                if domain == SelectorDomain::Edge {
                    p.selection_mesh.edge_count()
                } else {
                    selector::count(&p.evaluated, domain)?
                },
            )?;
            hits.push(Selection {
                domain,
                indices: e.indices.clone(),
                ..whole(&path)?
            });
        }
    }
    if hits.is_empty() {
        return Err(invalid("no capture target"));
    }
    Ok(hits)
}
fn subset(t: &TriMesh, keep: impl Fn(usize) -> bool) -> Arc<TriMesh> {
    Arc::new(face_subset(
        t,
        (0..t.indices.len()).filter(|&i| keep(i)),
        false,
    ))
}

/// A selection uses the original position indices for overlays. A standalone
/// material batch can compact them so its cost scales with the selected faces.
pub(crate) fn face_subset(
    t: &TriMesh,
    ids: impl IntoIterator<Item = usize>,
    compact: bool,
) -> TriMesh {
    let mut out = TriMesh::default();
    if !compact {
        out.positions.clone_from(&t.positions);
    }
    let mut remap = std::collections::HashMap::new();
    for i in ids {
        let tri = t.indices[i];
        out.indices.push(if compact {
            tri.map(|v| {
                *remap.entry(v).or_insert_with(|| {
                    out.positions.push(t.positions[v as usize]);
                    (out.positions.len() - 1) as u32
                })
            })
        } else {
            tri
        });
        if let Some(slot) = t.face_materials.get(i) {
            out.face_materials.push(slot.clone());
        }
        if let Some(group) = t.face_groups.get(i) {
            out.face_groups.push(group.clone());
        }
        if let Some(origin) = t.face_provenance.get(i) {
            out.face_provenance.push(*origin);
        }
        if let Some(x) = t.is_original_edge.get(i) {
            out.is_original_edge.push(*x);
        }
        if let Some(x) = t.sources.get(i) {
            out.sources.push(*x);
        }
        let range = i * 3..i * 3 + 3;
        if !t.corner_normals.is_empty() {
            out.corner_normals
                .extend_from_slice(&t.corner_normals[range.clone()]);
        }
        if !t.corner_colors.is_empty() {
            out.corner_colors
                .extend_from_slice(&t.corner_colors[range.clone()]);
        }
        for (k, u) in &t.corner_uvs {
            out.corner_uvs
                .entry(k.clone())
                .or_default()
                .extend_from_slice(&u[range.clone()]);
        }
    }
    out
}
fn render_scene(
    s: &Snapshot,
    req: &InspectRequest,
    cfg: &mut r::RenderConfig,
) -> Result<r::RenderScene> {
    let hits = targets(s, req)?;
    let hide = req.hide.as_deref().unwrap_or_default();
    let isolated = req.isolate == Some(true) || req.visibility == Some(Visibility::Isolate);
    let mut scene = r::RenderScene::default();
    let mut selected = vec![];
    let mut frame: Option<Aabb3> = None;
    for (path, p) in &s.world.parts {
        let hit = hits.iter().find(|h| h.part == *path);
        if hide.contains(path) || isolated && hit.is_none() {
            continue;
        }
        let q = &p.placed;
        let mut mesh = p.mesh.clone();
        let mut control = Some(p.control_surface.clone());
        let mut b = q.world_aabb;
        if let Some(h) = hit {
            let m = &p.evaluated;
            let point = |v: u32| q.matrix().transform_point3(m.vertices[v as usize]);
            if matches!(
                h.domain,
                SelectorDomain::Edge
                    | SelectorDomain::Vertex
                    | SelectorDomain::Face
                    | SelectorDomain::FaceGroup
                    | SelectorDomain::Feature
            ) {
                let mut vs = selector::indexed_vertices(&p.selection_mesh, h.domain, &h.indices)?;
                let mut faces = BTreeSet::new();
                match h.domain {
                    SelectorDomain::Vertex => {
                        cfg.highlight_vertices.extend(vs.iter().copied().map(point))
                    }
                    SelectorDomain::Edge => {
                        for &i in &h.indices {
                            let (a, b) = p
                                .selection_mesh
                                .edge_at(i)
                                .ok_or_else(|| invalid("unknown edge"))?;
                            cfg.highlight_edges.push((point(a), point(b)));
                        }
                    }
                    _ => {
                        faces.extend(h.indices.iter().copied());
                    }
                }
                if isolated {
                    for _ in 0..req
                        .context_rings
                        .unwrap_or_default()
                        .min(m.faces.len() as u32)
                    {
                        let prev = vs.len();
                        let next: BTreeSet<_> = vs
                            .iter()
                            .flat_map(|&v| p.selection_mesh.incident_faces(v).iter().copied())
                            .collect();
                        for i in next {
                            faces.insert(i);
                            vs.extend(&m.faces[i as usize].vertices);
                        }
                        if prev == vs.len() {
                            break;
                        }
                    }
                    if faces.is_empty() {
                        continue;
                    }
                    mesh = subset(&mesh, |i| faces.contains(&p.mesh.sources[i].face));
                    control = None;
                }
                if let Some(bounds) =
                    Aabb3::from_points(&vs.into_iter().map(point).collect::<Vec<_>>())
                {
                    b = bounds;
                }
            }
            if let CaptureTarget::Anchor(a) = &req.target {
                cfg.highlight_vertices
                    .push(q.world_anchor(Some(&a.anchor))?.0);
            }
            frame = Some(frame.map_or(b, |a| a.union(b)));
        }
        let hash = ContentHash::from_bytes(path.as_bytes()).0;
        let mut color = [1.; 4];
        for i in 0..3 {
            color[i] = 0.15 + 0.85 * hash[i] as f32 / 255.;
        }
        let weights = req.crease_mask_channel.map(|channel| {
            let mut w = vec![0f32; p.mesh.positions.len()];
            let m = &p.evaluated;
            match channel {
                CreaseMaskChannel::Crease => {
                    for (&(a, b), v) in &m.edge_creases {
                        for i in [a, b] {
                            w[i as usize] = w[i as usize].max(v.min(1.) as f32)
                        }
                    }
                }
                CreaseMaskChannel::UvSeam => {
                    for &(a, b) in &m.uv_seams {
                        w[a as usize] = 1.;
                        w[b as usize] = 1.;
                    }
                }
                CreaseMaskChannel::ModifierWeight => {
                    if let Some(h) = hit
                        && let Ok(ids) =
                            selector::indexed_vertices(&p.selection_mesh, h.domain, &h.indices)
                    {
                        for i in ids {
                            w[i as usize] = 1.;
                        }
                    }
                }
            }
            w
        });
        let mut groups = vec![(path.clone(), mesh, &p.material)];
        if !p.materials.is_empty()
            && (matches!(cfg.mode, r::RenderMode::MaterialPreview)
                || matches!(
                    cfg.style,
                    r::RenderStyle::TexturedLit | r::RenderStyle::TexturedWire
                ))
        {
            let (_, mesh, _) = groups.pop().unwrap();
            if mesh.face_materials.is_empty() {
                groups.push((path.clone(), mesh, &p.material));
            } else {
                for slot in mesh.face_materials.iter().collect::<BTreeSet<_>>() {
                    let group = subset(&mesh, |i| mesh.face_materials[i] == *slot);
                    groups.push((
                        format!("{path}.{slot}"),
                        group,
                        p.materials.get(slot).unwrap_or(&p.material),
                    ));
                }
            }
        }
        for (id, mut mesh, material) in groups {
            if cfg.mode == r::RenderMode::MaterialPreview
                || matches!(
                    cfg.style,
                    r::RenderStyle::TexturedLit | r::RenderStyle::TexturedWire
                )
            {
                for texture in material.textures.values() {
                    if let (Some(uri), Some(hash)) = (
                        &texture.uri,
                        texture.extensions.get("hash").and_then(Value::as_str),
                    ) && ContentHash::from_bytes(&read(Path::new(uri))?).to_string() != hash
                    {
                        return Err(invalid(format!("texture hash mismatch {uri}")));
                    }
                }
            }
            if hit.is_some() {
                selected.push(id.clone());
            }
            // Authored transforms have already been applied by the kernel. Select
            // the derived channel once, without applying a second shader transform.
            let channel = material
                .textures
                .get(&TextureSlot::Albedo)
                .and_then(|v| v.uv_channel.as_deref())
                .unwrap_or("uv0");
            if let Some(uv) = mesh
                .corner_uvs
                .get(&format!("{channel}.transformed"))
                .or_else(|| {
                    (channel != "uv0")
                        .then(|| mesh.corner_uvs.get(channel))
                        .flatten()
                })
                .cloned()
            {
                Arc::make_mut(&mut mesh).corner_uvs.insert("uv0".into(), uv);
            }
            scene.instances.push(r::RenderInstance {
                id,
                part_id: q.key.part_id.clone(),
                mesh,
                control_mesh: control.clone(),
                transform: q.transform,
                world_aabb: b,
                material: render_material(material),
                part_color: color,
                vertex_weights: weights.clone(),
                visible: true,
            });
        }
        if req.overlay.iter().flatten().any(|x| x == "bounds") {
            scene.overlays.push(OverlayDto::Box {
                bounds: b,
                color: [0.2, 0.8, 1., 1.],
            });
        }
    }
    if selected.is_empty() && cfg.highlight_vertices.is_empty() && cfg.highlight_edges.is_empty() {
        return Err(invalid("all capture targets hidden"));
    }
    if req.visibility == Some(Visibility::Ghost) {
        cfg.visibility = r::VisibilityFilter::Ghost {
            targets: selected,
            context_alpha: 0.18,
        };
    }
    if let CaptureTarget::Bounds(b) = req.target {
        frame = Some(b);
    }
    if let Some(frame) = frame
        && req.frame != Some(Frame::TargetAndContext)
    {
        for i in &mut scene.instances {
            i.world_aabb = frame;
        }
    }
    if cfg.mode == r::RenderMode::ErrorOverlay
        || req.overlay.iter().flatten().any(|s| s == "diagnostics")
    {
        for d in &s.diagnostics {
            if let Some(bounds) = d.bounds
                && (!isolated
                    || d.parts
                        .iter()
                        .any(|p| hits.iter().any(|h| h.part == p.as_str())))
            {
                scene.overlays.push(OverlayDto::Box {
                    bounds,
                    color: [1., 0.2, 0.1, 1.],
                });
            }
        }
    }
    Ok(scene)
}

fn references(
    scene: &mut r::RenderScene,
    state: &ReviewState,
    base: &Path,
    req: &InspectRequest,
    view: &str,
    s: &Snapshot,
) -> Result<()> {
    use r::DepthMode as Depth;
    if req.compare_layer == Some(CompareLayer::ModelOnly) {
        return Ok(());
    }
    let direction;
    let view = if view.is_empty() {
        direction = match &req.direction {
            Some(CaptureDirection::View(v)) => name(v),
            Some(CaptureDirection::Vector(_)) => "custom".to_string(),
            None => "iso_fr".to_string(),
        };
        direction.as_str()
    } else {
        view
    };
    for id in req.refs.iter().flatten() {
        let image = state
            .reference_images
            .iter()
            .find(|x| review::image_id(x) == id)
            .ok_or_else(|| invalid(format!("unknown reference image {id}")))?;
        scene.ref_images.push(match image {
            ReferenceImage::WorldPlane {
                uri,
                enabled,
                opacity,
                position,
                rotation_xyzw,
                width,
                height,
                depth_mode,
                cameras,
                align_part,
                align_anchor,
                ..
            } => {
                if !enabled
                    || !view.is_empty()
                        && cameras
                            .as_ref()
                            .is_some_and(|v| !v.iter().any(|x| x == view))
                {
                    continue;
                }
                let (mut position, mut rotation) = (*position, *rotation_xyzw);
                if let Some(part) = align_part {
                    let q = &s.world.part(part.as_str())?.placed;
                    let (origin, frame) = q.world_anchor(align_anchor.as_ref())?;
                    position = origin + frame * position;
                    rotation = frame * rotation;
                }
                let path = base.join(uri);
                let height = if let Some(h) = height {
                    *h
                } else {
                    let tex = io::load_and_verify_texture(&path, None)?;
                    width * tex.height as f64 / tex.width as f64
                };
                r::RenderRefImage::WorldPlane {
                    id: id.clone(),
                    path,
                    position,
                    rotation,
                    width: *width,
                    height,
                    opacity: *opacity as f32,
                    depth_mode: match depth_mode {
                        PlaneDepth::Behind => Depth::Behind,
                        PlaneDepth::InScene => Depth::InScene,
                        PlaneDepth::Overlay => Depth::Overlay,
                    },
                }
            }
            ReferenceImage::CameraOverlay {
                uri,
                camera,
                enabled,
                opacity,
                blend,
                fit,
                depth_mode,
                ..
            } => {
                if !enabled || (!view.is_empty() && camera != view) {
                    continue;
                }
                r::RenderRefImage::CameraOverlay {
                    id: id.clone(),
                    path: base.join(uri),
                    opacity: *opacity as f32,
                    depth_mode: match depth_mode {
                        OverlayDepth::Behind => Depth::Behind,
                        OverlayDepth::Overlay => Depth::Overlay,
                    },
                    blend: match blend {
                        Blend::Alpha => r::BlendMode::Alpha,
                        Blend::Difference => r::BlendMode::Difference,
                        Blend::Outline => r::BlendMode::Outline,
                    },
                    fit: match fit {
                        OverlayFit::Contain => r::ImageFit::Contain,
                        OverlayFit::Cover => r::ImageFit::Cover,
                        OverlayFit::Stretch => r::ImageFit::Stretch,
                    },
                }
            }
        });
    }
    Ok(())
}
fn perspective_planes(c: &CameraDef, b: Aabb3) -> (f64, f64) {
    let offset = c.target - c.position;
    let dist = offset.length();
    let forward = offset / dist;
    let (mut min_z, mut max_z) = (f64::INFINITY, f64::NEG_INFINITY);
    for x in [b.min.x, b.max.x] {
        for y in [b.min.y, b.max.y] {
            for z in [b.min.z, b.max.z] {
                let depth = (DVec3::new(x, y, z) - c.position).dot(forward);
                min_z = min_z.min(depth);
                max_z = max_z.max(depth);
            }
        }
    }
    let far = (max_z * 1.15).max(dist * 2.0).max(1.0);
    let near = if min_z <= 0.0 {
        (far * 5e-4).max(0.005)
    } else {
        (min_z * 0.5).max(far * 1e-4).max(0.001)
    };
    (near, far)
}
pub(crate) fn named_camera(c: &CameraDef, b: Aabb3, preset: r::CapturePreset) -> r::CameraSnapshot {
    let (w, h) = preset.dimensions();
    let aspect = w as f64 / h as f64;
    let up = c.up.unwrap_or(DVec3::Y);
    let (near, far, projection, projection_matrix) =
        if c.projection == Some(Projection::Orthographic) {
            let near = 0.001;
            let far = (c.position.distance(b.center()) + b.diagonal()).max(1.) * 2.;
            let half = c.ortho_height.unwrap_or(b.diagonal()) / 2.;
            (
                near,
                far,
                r::Projection::Orthographic,
                DMat4::orthographic_rh(-half * aspect, half * aspect, -half, half, near, far),
            )
        } else {
            let (near, far) = perspective_planes(c, b);
            (
                near,
                far,
                r::Projection::Perspective,
                DMat4::perspective_rh(c.fov_deg.unwrap_or(40.).to_radians(), aspect, near, far),
            )
        };
    r::CameraSnapshot {
        views: vec![r::CameraView {
            frame_bounds: b,
            viewport: [0, 0, w, h],
            eye: c.position,
            target: c.target,
            up,
            projection,
            view: DMat4::look_at_rh(c.position, c.target, up),
            projection_matrix,
            near,
            far,
        }],
    }
}
impl Session {
    pub fn inspect(&mut self, req: InspectRequest, out_dir: &Path) -> Result<InspectResult> {
        self.capture_request(req, Some(out_dir))
    }
    pub(crate) fn capture_request(
        &mut self,
        req: InspectRequest,
        out_dir: Option<&Path>,
    ) -> Result<InspectResult> {
        req.validate()?;
        let current = if self.is_indexed() {
            if !matches!(req.compare, None | Some(Compare::Base(CompareBase::None)))
                || req.compare_layer.is_some()
                || req.refs.is_some()
                || req.overlay.is_some()
            {
                return Err(invalid(
                    "indexed capture has no comparison, references or scene overlays",
                ));
            }
            None
        } else {
            self.ensure()?;
            Some(self.snapshot()?)
        };
        let previous = match &req.compare {
            None | Some(Compare::Base(CompareBase::None)) => None,
            Some(Compare::Revision(r)) if *r == self.revision => current.as_ref(),
            Some(c) => Some(
                self.previous
                    .as_ref()
                    .filter(|p| !matches!(c,Compare::Revision(v) if *v!=p.revision))
                    .ok_or_else(|| invalid("comparison revision is not retained"))?,
            ),
        };
        let mut out = InspectResult {
            revision: self.revision,
            review_revision: self.review_revision(),
            ..Default::default()
        };
        let mut files = vec![];
        let views = req.views.clone().unwrap_or_else(|| vec![String::new()]);
        if views.is_empty() {
            return Err(invalid("empty view list"));
        }
        // Scope to this exact request and the evaluated scene. Changes to
        // check diagnostics, comparisons or mutable image inputs bypass reuse.
        let request = (previous.is_none()
            && current.as_ref().is_none_or(|s| s.diagnostics.is_empty())
            && self
                .review
                .as_ref()
                .is_none_or(|state| state.reference_images.is_empty()))
        .then(|| digest(&req))
        .transpose()?;
        let mut queue = frames::Queue::default();
        for (i, view) in views.iter().enumerate() {
            let mut before = None;
            let mut lock = None;
            for (s, kind) in previous
                .into_iter()
                .map(|p| (Some(p), "before"))
                .chain(std::iter::once((current.as_ref(), "inspect")))
            {
                let (mut scene, mut cfg, revision) = if let Some(s) = s {
                    let (scene, cfg) = prepare_view(
                        s,
                        self.review
                            .as_ref()
                            .ok_or_else(|| invalid("missing review"))?,
                        &self.inputs.base,
                        &req,
                        view,
                    )?;
                    (scene, cfg, s.revision)
                } else {
                    let mut cfg = config(&req, view)?;
                    let scene = render_indexed(
                        self.indexed
                            .as_ref()
                            .ok_or_else(|| invalid("no indexed mesh"))?,
                        self.revision,
                        &req,
                        &mut cfg,
                    )?;
                    (scene, cfg, self.revision)
                };
                if lock.is_some() {
                    cfg.camera.locked = lock.take();
                }
                if self.renderer.is_none() {
                    self.renderer = Some(r::HeadlessRenderer::new()?);
                }
                let renderer = self.renderer.as_mut().unwrap();
                if req.compare_layer == Some(CompareLayer::ReferenceOnly) {
                    if cfg.camera.locked.is_none() {
                        cfg.camera.locked = Some(renderer.capture(&scene, &cfg)?.camera);
                    }
                    scene.instances.clear();
                    scene.overlays.clear();
                    cfg.highlight_vertices.clear();
                    cfg.highlight_edges.clear();
                }
                let key = request
                    .filter(|_| {
                        scene.ref_images.is_empty()
                            && scene.overlays.is_empty()
                            && scene.instances.iter().all(|instance| {
                                let m = &instance.material;
                                m.albedo_texture.is_none()
                                    && m.normal_texture.is_none()
                                    && m.roughness_texture.is_none()
                                    && m.metallic_texture.is_none()
                                    && m.ao_texture.is_none()
                            })
                    })
                    .map(|hash| (revision, out.review_revision, hash.0, i));
                let output = frames::Output {
                    cache: &mut self.scene_frames,
                    key: key.as_ref(),
                    path: None,
                    parallel: previous.is_none() && views.len() > 1,
                };
                let (capture, reused) = queue.capture(renderer, &scene, &cfg, output)?;
                out.reused_images += usize::from(reused);
                if req.lock_camera.unwrap_or(true) {
                    lock = Some(capture.camera.clone());
                }
                out.adapter = renderer.adapter_info().name.clone();
                out.backend = format!("{:?}", capture.backend);
                out.width = capture.width;
                out.height = capture.height;
                out.samples = capture.samples;
                out.cameras.push(capture.camera);
                out.warnings.extend(capture.warnings);
                out.drawn_instances = capture.drawn_instances;
                if req.msaa.is_some_and(|msaa| msaa as u32 != capture.samples) {
                    out.warnings
                        .push(format!("renderer used {} samples", capture.samples));
                }
                if kind == "before" {
                    before = Some(files.len());
                }
                files.push((kind, revision, i, capture.png));
                if kind == "inspect"
                    && let Some(index) = before
                {
                    let diff =
                        r::diff_images(files[index].3.bytes()?, files.last().unwrap().3.bytes()?)?;
                    files.push(("diff", revision, i, frames::Image::ready(diff)));
                }
            }
        }
        queue.finish(&mut self.scene_frames)?;
        if let Some(dir) = out_dir {
            fs::create_dir_all(dir).map_err(invalid)?;
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let stem = format!("capture-{}-{}-{id}", std::process::id(), self.revision.0);
            let temp = dir.join(format!(".{stem}.tmp"));
            let dest = dir.join(stem);
            fs::create_dir(&temp).map_err(invalid)?;
            let write = || -> Result<()> {
                for (kind, rev, i, png) in files {
                    let name = format!("{i}-{kind}.png");
                    let png = png.bytes()?;
                    fs::write(temp.join(&name), png).map_err(invalid)?;
                    let path = dest.join(name);
                    out.artifacts.push(ArtifactRef {
                        path: path.to_string_lossy().into_owned(),
                        kind: kind.into(),
                        revision: Some(rev),
                        bytes: Some(png.len() as u64),
                        extensions: Extensions::default(),
                    });
                    out.paths.push(path);
                }
                fs::rename(&temp, &dest).map_err(invalid)
            };
            if let Err(e) = write() {
                let _ = fs::remove_dir_all(temp);
                return Err(e);
            }
        }
        Ok(out)
    }
}

fn prepare_view(
    s: &Snapshot,
    state: &ReviewState,
    base: &Path,
    req: &InspectRequest,
    view: &str,
) -> Result<(r::RenderScene, r::RenderConfig)> {
    let camera = state
        .cameras
        .as_ref()
        .and_then(|m| m.get(view))
        .or_else(|| s.doc.cameras.get(view));
    if camera.is_some() && req.look_at.is_some() {
        return Err(invalid("look_at conflicts with a named camera"));
    }
    let mut cfg = config(req, if camera.is_some() { "" } else { view })?;
    if req.space == Some(Space::Local) {
        let hits = targets(s, req)?;
        if hits.len() != 1 {
            return Err(invalid("local camera needs one placement"));
        }
        use r::CameraDirection::*;
        let dir = match cfg.camera.direction {
            Front => DVec3::Z,
            Back => -DVec3::Z,
            Right => -DVec3::X,
            Left => DVec3::X,
            Top => DVec3::Y,
            Bottom => -DVec3::Y,
            IsoFR => DVec3::new(-1., 0.78, 1.),
            IsoFL => DVec3::new(1., 0.78, 1.),
            IsoBR => DVec3::new(-1., 0.78, -1.),
            IsoBL => DVec3::new(1., 0.78, -1.),
            Custom(d) => d,
        };
        if matches!(
            cfg.camera.direction,
            Front | Back | Left | Right | Top | Bottom
        ) && req.projection.is_none()
        {
            cfg.camera.projection = r::Projection::Orthographic;
        }
        let placement = s.world.part(&hits[0].part)?.placed.transform;
        cfg.camera.direction = Custom(placement.rotation * dir);
        if let Some(p) = req.look_at {
            cfg.target = Some(placement.matrix()?.transform_point3(p));
        }
    }
    let mut scene = render_scene(s, req, &mut cfg)?;
    references(&mut scene, state, base, req, view, s)?;
    if let Some(camera) = camera {
        cfg.camera.locked = Some(named_camera(
            camera,
            s.world.bounds.ok_or_else(|| invalid("no bounds"))?,
            cfg.preset,
        ));
    }

    Ok((scene, cfg))
}

fn render_indexed(
    part: &indexed::IndexedPart,
    revision: Revision,
    req: &InspectRequest,
    cfg: &mut r::RenderConfig,
) -> Result<r::RenderScene> {
    use CaptureTarget as T;
    use SelectorDomain as D;
    let id = part.id.as_str();
    if req.hide.iter().flatten().any(|name| name == id) {
        return Err(invalid("indexed target hidden"));
    }
    let mesh = &part.mesh;
    let mut scene = r::RenderScene::default();
    let target = match &req.target {
        T::Snapshot(s) if s.part == part.id && s.instance.is_none() && s.element.is_none() => None,
        T::Snapshot(s) => Some(EditTarget::Snapshot(s.clone())),
        T::Element(e) => Some(EditTarget::Element(e.clone())),
        T::Selector(s) => Some(EditTarget::Selector(s.clone())),
        T::Parts(p) if p.len() == 1 && p[0] == part.id => None,
        T::Path(p) if p == id => None,
        T::Paths(p) if p.len() == 1 && p[0] == id => None,
        _ => {
            return Err(invalid(
                "use the indexed part or a vertex, edge or face selection",
            ));
        }
    };
    let mut bounds = None;
    let isolated = req.isolate == Some(true) || req.visibility == Some(Visibility::Isolate);
    let mut faces = BTreeSet::new();
    let point = |v| mesh.point(v).unwrap();
    let mut subset = false;
    if let Some(target) = target {
        let ctx = direct::Direct {
            part: &part.id,
            node: &part.node,
            tags: &[],
            material: None,
            transform: Transform3::default(),
            revision,
            snapshot: Some(part.snapshot),
        };
        let (domain, ids) = ctx.resolve(mesh, &part.provenance, &target)?;
        let mut vs = selector::indexed_vertices(mesh, domain, &ids)?;
        match domain {
            D::Vertex => cfg.highlight_vertices.extend(vs.iter().copied().map(point)),
            D::Edge => {
                for i in ids {
                    let (a, b) = mesh.edge_at(i).ok_or_else(|| invalid("unknown edge"))?;
                    cfg.highlight_edges.push((point(a), point(b)));
                }
            }
            D::Face | D::FaceGroup | D::Feature => faces.extend(ids),
            _ => {}
        }
        subset = isolated && !matches!(domain, D::Part | D::Instance);
        if subset {
            for _ in 0..req.context_rings.unwrap_or_default() {
                let old = vs.len();
                faces.extend(
                    vs.iter()
                        .flat_map(|&v| mesh.incident_faces(v).iter().copied()),
                );
                for &f in &faces {
                    vs.extend(mesh.face_vertices(f).unwrap());
                }
                if vs.len() == old {
                    break;
                }
            }
            if faces.is_empty() {
                return Ok(scene);
            }
        }
        if req.frame != Some(Frame::TargetAndContext) {
            bounds = Aabb3::from_points(&vs.into_iter().map(point).collect::<Vec<_>>());
        }
    }
    let tri = if subset {
        k::indexed_faces(mesh, &faces)?
    } else {
        k::indexed_geometry(mesh)?.0
    };
    let b = bounds
        .or_else(|| Aabb3::from_points(&tri.positions))
        .ok_or_else(|| invalid("empty indexed target"))?;
    if tri.indices.is_empty() {
        return Err(invalid(
            "no surface. Select a loose vertex or edge with isolate=true",
        ));
    }
    scene.instances.push(r::RenderInstance {
        id: id.to_owned(),
        part_id: part.id.clone(),
        mesh: Arc::new(tri),
        control_mesh: None,
        transform: Transform3::default(),
        world_aabb: b,
        material: Default::default(),
        part_color: [0.32, 0.65, 0.8, 1.],
        vertex_weights: None,
        visible: true,
    });
    Ok(scene)
}
