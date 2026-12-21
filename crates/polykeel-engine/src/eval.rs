use super::*;
use cache::{Cache, CachedNode};
use polykeel_mesh::{AnchorPose as Pose, ExternalUvStream};

#[derive(Clone, Default)]
pub(crate) struct Inputs {
    pub legacy_snapshot: bool,
    pub base: PathBuf,
    pub files: BTreeMap<PathBuf, Arc<[u8]>>,
    // Keep pending writes separate from caller-registered, read-only inputs.
    pub sources: BTreeMap<PathBuf, prefab::SourceEdit>,
    pub revision: Revision,
    pub profile: Option<CheckpointProfile>,
}
#[derive(Clone, Default, Serialize)]
struct Settings {
    variant: Option<Variant>,
    tier: Option<DetailTier>,
    layers: Option<Vec<String>>,
}
impl Settings {
    fn enabled(&self, doc: &SceneDocument, owns: impl Fn(&RefinementLayerDef) -> bool) -> bool {
        let active = self.layers.as_ref().or(doc.active_layers.as_ref());
        let mut layers = doc.layers.iter().filter(|(_, l)| owns(l)).peekable();
        layers.peek().is_none()
            || layers.any(|(id, l)| {
                l.enabled
                    && active.is_none_or(|list| list.contains(id))
                    && l.detail_tier.zip(self.tier).is_none_or(|(l, t)| l <= t)
            })
    }
    fn from_reference(r: &SceneReferenceDef) -> Self {
        Self {
            variant: r.variant,
            tier: r.detail_tier,
            layers: r.active_layers.clone(),
        }
    }
    fn part(&self, doc: &SceneDocument, id: &PartId, p: &PartDef) -> Option<PartDef> {
        if !self.enabled(doc, |l| l.parts.iter().flatten().any(|v| v == id))
            || p.detail_tier.zip(self.tier).is_some_and(|(l, t)| l > t)
        {
            return None;
        }
        let mut p = p.clone();
        p.variant = self.variant.or(p.variant);
        if let Some(v) = p.variants.get(&p.variant.unwrap_or(Variant::Default)) {
            if let Some(g) = &v.geometry {
                p.geometry = g.clone();
            }
            if let Some(m) = &v.material {
                p.material = Some(m.clone());
            }
            if let Some(s) = &v.modifiers {
                p.modifiers = s.clone();
            }
            if let Some(o) = &v.material_overrides {
                p.material_overrides = o.clone();
            }
            if let Some(a) = &v.uv_attachments {
                p.uv_attachments = a.clone();
            }
        }
        p.detail_tier = p.detail_tier.or(self.tier);
        p.modifiers.retain(|m| {
            m.enabled()
                && self.enabled(doc, |l| {
                    l.modifiers
                        .iter()
                        .flatten()
                        .any(|r| r.part == *id && r.modifier_id == *m.id())
                })
        });
        Some(p)
    }
}
fn material(doc: &SceneDocument, slot: &MaterialSlotId, base: &Path) -> Result<MaterialDef> {
    let mut mat = doc.materials.get(slot).cloned().unwrap_or_default();
    for t in mat.textures.values_mut() {
        let path = if let Some(id) = t.resource.take() {
            let res = resource(doc, &id)?;
            if let Some(expected) = res.hash {
                t.extensions.insert("hash".into(), json!(expected));
            }
            res.uri.clone()
        } else {
            t.uri
                .clone()
                .ok_or_else(|| invalid("missing texture path"))?
        };
        t.uri = Some(base.join(path).to_string_lossy().into());
    }
    Ok(mat)
}
struct UvSource {
    path: PathBuf,
    part: PartId,
    variant: Variant,
    geometry: ContentHash,
    topology: ContentHash,
}

#[derive(Default)]
struct UvInputs {
    digests: Vec<ContentHash>,
    sources: BTreeMap<String, UvSource>,
    edited: bool,
}

fn attach(g: &mut k::Generated, id: &PartId, variant: Variant, uv: &UvInputs) -> Result<()> {
    let tri = k::surface_trimesh(g)?;
    let mut starts = vec![0usize];
    for f in &g.faces {
        starts.push(starts.last().unwrap() + f.vertices.len());
    }
    let geometry = tri.geometry_hash()?;
    let topology = tri.topology_hash();
    for (channel, src) in &uv.sources {
        // A pending attachment is read after the stack. Preserve the original
        // loader's identity and malformed-map diagnostics for unrelated jobs.
        if uv.edited
            && src.part == *id
            && src.variant == variant
            && (src.geometry != geometry || src.topology != topology)
        {
            return Err(error(
                DiagnosticCode::UvRebindRequired,
                format!(
                    "{channel}: edited mesh differs from external UV source; detach and rebind"
                ),
            ));
        }
        let loaded = io::load_uv_attachment_for_variant(
            &src.path,
            id,
            variant,
            geometry,
            topology,
            tri.indices.len() * 3,
        )?;
        if loaded.manifest.channel != *channel {
            return Err(error(DiagnosticCode::UvRebindRequired, "wrong UV channel"));
        }
        let mut indices = vec![u32::MAX; *starts.last().unwrap()];
        for (i, s) in tri.sources.iter().enumerate() {
            for (j, &c) in s.corners.iter().enumerate() {
                let n = 3 * i + j;
                let prev = &mut indices[starts[s.face as usize] + c as usize];
                if *prev != u32::MAX && loaded.uvs[*prev as usize] != loaded.uvs[n] {
                    return Err(error(
                        DiagnosticCode::UvMappingAmbiguous,
                        "conflicting polygon corner",
                    ));
                }
                *prev = n as u32;
            }
        }
        if indices.contains(&u32::MAX) {
            return Err(error(
                DiagnosticCode::UvMappingAmbiguous,
                "unmapped polygon corner",
            ));
        }
        let stream = ExternalUvStream {
            part: id.clone(),
            variant: name(variant),
            topology_hash: g.topology_hash(),
            corner_mapping_hash: g.corner_mapping_hash(),
            values: loaded.uvs,
            corner_indices: indices,
        };
        g.mesh.external_uvs.insert(channel.clone(), stream);
    }
    Ok(())
}
fn bind(g: &mut k::Generated, id: &PartId, p: &PartDef) -> Result<()> {
    for (key, a) in &p.anchors {
        let pose = match a {
            AnchorDef::Pose(v) => Pose {
                position: v.position,
                axis: v.axis,
                frame: v.frame,
            },
            AnchorDef::Binding { bind } => {
                let ids = selector::Context {
                    part: id,
                    node: &p.geometry,
                    tags: &p.tags,
                    m: g,
                }
                .local(bind, p.transform)?;
                let vs = selector::vertices(g, bind.domain, &ids)?;
                if vs.is_empty() {
                    return Err(error(DiagnosticCode::AttachmentUnresolved, key));
                }
                Pose {
                    position: vs.iter().map(|&i| g.vertices[i as usize]).sum::<DVec3>()
                        / vs.len() as f64,
                    ..Default::default()
                }
            }
        };
        g.mesh.anchors.insert(key.clone(), pose);
    }
    Ok(())
}
fn uv_inputs(doc: &SceneDocument, base: &Path, uv: &UvAttachments) -> Result<UvInputs> {
    let mut inputs = UvInputs::default();
    let result = &mut inputs.digests;
    for (channel, id) in uv {
        result.push(digest(&(channel, id))?);
        let res = resource(doc, id)?;
        let path = base.join(&res.uri);
        let bytes = read(&path)?;
        result.push(checked_hash(&bytes, res)?);
        let manifest: UvAttachment = serde_json::from_slice(&bytes).map_err(invalid)?;
        inputs.sources.insert(
            channel.clone(),
            UvSource {
                path: path.clone(),
                part: manifest.part_id,
                variant: manifest.variant,
                geometry: manifest.source_geometry_hash,
                topology: manifest.source_topology_hash,
            },
        );
        for f in [
            if let CornerMap::Path(p) = manifest.corner_map {
                Some(p)
            } else {
                None
            },
            if let UvData::Path(p) = manifest.data {
                Some(p)
            } else {
                None
            },
        ]
        .into_iter()
        .flatten()
        {
            if !Path::new(&f)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
            {
                return Err(error(
                    DiagnosticCode::UvMappingAmbiguous,
                    "expected a relative UV companion path",
                ));
            }
            result.push(ContentHash::from_bytes(&read(&path.with_file_name(f))?));
        }
    }
    Ok(inputs)
}

fn with_context(err: PolykeelError, context: impl std::fmt::Display) -> PolykeelError {
    match err {
        PolykeelError::Diagnostic { code, message } => {
            error(code, format_args!("{context}: {message}"))
        }
        PolykeelError::Cancelled => err,
        _ => invalid(format_args!("{context}: {err}")),
    }
}

struct PartError {
    cause: PolykeelError,
    modifier: Option<ModifierId>,
}
impl From<PolykeelError> for PartError {
    fn from(cause: PolykeelError) -> Self {
        Self {
            cause,
            modifier: None,
        }
    }
}
impl PartError {
    fn at(op: &ModifierDef) -> impl Fn(PolykeelError) -> Self + '_ {
        |cause| Self {
            cause,
            modifier: Some(op.id().clone()),
        }
    }
}

struct Build<'a> {
    doc: &'a SceneDocument,
    base: &'a Path,
    inputs: &'a Inputs,
    cache: &'a mut Cache,
    summary: &'a mut EvalSummary,
    settings: &'a Settings,
    done: BTreeSet<NodeId>,
    parts: BTreeSet<PartId>,
    stages: BTreeSet<ContentHash>,
    /// Only solve prefixes when placement can move a world edit or its targets.
    prefix: bool,
    poses: BTreeMap<PartId, Transform3>,
    copies: BTreeMap<&'a PartId, Vec<(&'a InstanceId, &'a InstanceDef)>>,
}

fn world_edit(op: &ModifierDef) -> bool {
    matches!(
        op,
        ModifierDef::ProjectVertices { .. }
            | ModifierDef::TransferSurface { .. }
            | ModifierDef::UvProject {
                method: UvMethod::WorldTiled,
                output: UvOutput::Authored,
                ..
            }
            | ModifierDef::UvProject {
                space: Some(Space::World),
                output: UvOutput::Authored,
                ..
            }
            | ModifierDef::Bisect {
                space: Space::World,
                ..
            }
    )
}
impl Build<'_> {
    // Depth-first postorder includes target parts as well as node dependencies.
    fn node(&mut self, id: &NodeId) -> Result<()> {
        if self.done.contains(id) {
            return Ok(());
        }
        let op = &self.doc.nodes[id];
        self.eval_node(id, op).map_err(|err| {
            let value = json!(op);
            let kind = value["op"].as_str().unwrap_or("unknown");
            with_context(err, format_args!("node '{id}' ({kind})"))
        })
    }
    fn eval_node(&mut self, id: &NodeId, op: &NodeOp) -> Result<()> {
        let mut deps = vec![];
        for dep in nodes::dependencies(op) {
            self.node(dep)?;
            deps.push(self.cache.nodes[dep].hash);
        }
        match op {
            NodeOp::ProjectDecal { target_parts, .. } => {
                for p in target_parts {
                    self.part(p)?;
                    if !self.parts.contains(p) {
                        return Err(invalid("inactive decal target"));
                    }
                    let (_, part) = self
                        .cache
                        .parts
                        .get(p)
                        .ok_or_else(|| invalid("inactive decal target"))?;
                    deps.push(digest(&(part.geometry_hash, part.placed.transform))?);
                }
            }
            NodeOp::ImportMesh {
                resource: id,
                budget,
                ..
            } => {
                let res = resource(self.doc, id)?;
                let path = self.base.join(&res.uri);
                if let Some(limit) = budget.max_bytes
                    && fs::metadata(&path).map_err(invalid)?.len() > limit
                {
                    return Err(error(
                        DiagnosticCode::ResourceBudgetExceeded,
                        "import byte budget",
                    ));
                }
                deps.push(digest(&(res, checked_hash(&read(&path)?, res)?))?);
            }
            NodeOp::Checkpoint { resource: id, .. } => {
                let res = resource(self.doc, id)?;
                deps.push(digest(res)?);
                if !res.uri.starts_with("embedded:") {
                    deps.push(checked_hash(&read(&self.base.join(&res.uri))?, res)?);
                }
            }
            _ => {}
        }
        let hash = digest(&(op, deps, self.inputs.legacy_snapshot))?;
        if self.cache.nodes.get(id).is_some_and(|n| n.hash == hash) {
            self.summary.cached_nodes.push(id.clone());
        } else {
            // Keep the existing slot data through single-input geometry operations.
            let mut imported_materials = match nodes::dependencies(op).as_slice() {
                [parent] => self.cache.nodes[*parent].imported_materials.clone(),
                _ => BTreeMap::new(),
            };
            let output = Arc::new(nodes::generate(
                id,
                op,
                self.cache,
                self.doc,
                self.base,
                self.inputs.legacy_snapshot,
                &mut imported_materials,
            )?);
            self.cache.nodes.insert(
                id.clone(),
                CachedNode {
                    hash,
                    output,
                    imported_materials,
                },
            );
            self.summary.recomputed_nodes.push(id.clone());
            if !matches!(op, NodeOp::Checkpoint { .. }) {
                self.summary.recomputed_geometry += 1;
            }
        }
        self.done.insert(id.clone());
        Ok(())
    }
    fn part(&mut self, id: &PartId) -> Result<()> {
        if self.parts.contains(id) {
            return Ok(());
        }
        let Some(mut p) = self.settings.part(self.doc, id, &self.doc.parts[id]) else {
            return Ok(());
        };
        if self.prefix
            && let Some(stop) = p.modifiers.iter().position(world_edit)
        {
            p.modifiers.truncate(stop);
            p.material_overrides.clear();
            if !p.modifiers.iter().any(|op| matches!(op, ModifierDef::UvTransform { channel, .. } if p.uv_attachments.contains_key(channel))) {
                p.uv_attachments.clear();
            }
        }
        self.eval_part(id, p).map_err(|err| match err.modifier {
            Some(m) => with_context(err.cause, format_args!("part '{id}' (modifier '{m}')")),
            None => with_context(err.cause, format_args!("part '{id}'")),
        })
    }
    fn resolve_slot(&self, node: &NodeId, used: &MaterialSlotId) -> Result<MaterialDef> {
        if !self.doc.materials.contains_key(used)
            && let Some(existing) = self.cache.nodes[node].imported_materials.get(used)
        {
            return Ok(existing.clone());
        }
        material(self.doc, used, self.base)
    }
    fn eval_part(&mut self, id: &PartId, p: PartDef) -> std::result::Result<(), PartError> {
        self.node(&p.geometry)?;
        let profile = self.inputs.profile.unwrap_or(CheckpointProfile::Final);
        let slot = p
            .material
            .clone()
            .unwrap_or(MaterialSlotId::new("default")?);
        let variant = p.variant.unwrap_or(Variant::Default);
        let mut mat = self.resolve_slot(&p.geometry, &slot)?;
        let mut hash = digest(&(
            id,
            &p.geometry,
            self.cache.nodes[&p.geometry].hash,
            &p.anchors,
            p.anchors
                .values()
                .any(|a| matches!(a, AnchorDef::Binding {bind} if selector::uses_world(bind)))
                .then_some(p.transform),
            &p.tags,
            &slot,
            variant,
        ))?;
        let mut steps = Vec::new();
        let mut pending = !p.uv_attachments.is_empty();
        let mut uv = uv_inputs(self.doc, self.base, &p.uv_attachments)?;
        for op in &p.modifiers {
            use ModifierDef as M;
            if let M::UvProject {
                output: UvOutput::Preview,
                method,
                tile_size,
                space,
                ..
            } = op
            {
                mat.preview_projection = Some(
                    if *method == UvMethod::WorldTiled || *space == Some(Space::World) {
                        PreviewProjection::WorldBox
                    } else {
                        PreviewProjection::LocalBox
                    },
                );
                mat.preview_tile_size = tile_size.clone();
                continue;
            }
            let dependency = match op {
                M::Cleanup { .. } => Some(digest(&p.material_overrides.is_empty())?),
                M::FieldBlend { field, .. } => {
                    self.node(field).map_err(PartError::at(op))?;
                    Some(self.cache.nodes[field].hash)
                }
                M::TransferSurface {
                    source_part,
                    uv_channels,
                    ..
                } => {
                    self.part(source_part).map_err(PartError::at(op))?;
                    if !self.parts.contains(source_part) {
                        return Err(PartError::at(op)(invalid(format!(
                            "inactive transfer source {source_part}"
                        ))));
                    }
                    if let Some(channel) = uv_channels
                        .iter()
                        .find(|c| p.uv_attachments.contains_key(*c))
                    {
                        return Err(PartError::at(op)(error(
                            DiagnosticCode::UvRebindRequired,
                            format!("{channel}: cannot overwrite an attached UV channel"),
                        )));
                    }
                    // Attribute edits may leave geometry_hash unchanged. Hash the
                    // whole source stack and its resolved pose, including attachments.
                    let (source_hash, source) = &self.cache.parts[source_part];
                    let pose = self
                        .poses
                        .get(source_part)
                        .copied()
                        .unwrap_or(source.placed.transform);
                    Some(digest(&(source_hash, pose))?)
                }
                M::ProjectVertices { target_parts, .. } => {
                    let mut targets = Vec::new();
                    for target in target_parts.iter().filter(|t| *t != id) {
                        self.part(target).map_err(PartError::at(op))?;
                        if !self.parts.contains(target) {
                            return Err(PartError::at(op)(invalid(format!(
                                "inactive projection target {target}"
                            ))));
                        }
                        let part = &self.cache.parts[target].1;
                        let pose = self
                            .poses
                            .get(target)
                            .copied()
                            .unwrap_or(part.placed.transform);
                        targets.push((part.geometry_hash, pose));
                    }
                    Some(digest(&targets)?)
                }
                _ => None,
            };
            let world = modifiers::uses_world_space(op);
            let transform = if world_edit(op) {
                self.poses.get(id).copied().unwrap_or(p.transform)
            } else {
                p.transform
            };
            let attach = pending
                && matches!(op,M::UvTransform{channel,..} if p.uv_attachments.contains_key(channel));
            if attach {
                pending = false;
            } else if pending
                && matches!(
                    op,
                    M::Bisect { .. }
                        | M::Cleanup { .. }
                        | M::LoopCut { .. }
                        | M::BridgeLoops { .. }
                        | M::Bend { .. }
                        | M::Twist { .. }
                        | M::Taper { .. }
                        | M::CurveDeform { .. }
                        | M::ProjectVertices { .. }
                )
            {
                uv.edited = true;
            }
            hash = digest(&(
                hash,
                op,
                dependency,
                world.then_some(transform),
                attach.then_some(&uv.digests),
                matches!(op, M::Subdivide { .. }).then_some(profile),
            ))?;
            steps.push((hash, op, attach, transform));
            self.stages.insert(hash);
        }
        let world_material = p
            .material_overrides
            .iter()
            .any(|o| selector::uses_world(&o.selector));
        hash = digest(&(
            hash,
            &p.material_overrides,
            world_material.then_some(p.transform),
            &uv.digests,
        ))?;
        let hit = self.cache.parts.get(id).filter(|(prev, _)| *prev == hash);
        let mut part = if let Some((_, old)) = hit {
            self.summary.cached_parts.push(id.clone());
            old.clone()
        } else {
            self.summary.recomputed_parts.push(id.clone());
            let control = self.cache.mesh(&p.geometry)?.clone();
            let mut g = control.clone();
            let mut start = 0;
            // Resume from the deepest available prefix. Disabled steps never
            // allocate, mutate a corner, or contribute to the content key.
            for (i, (h, _, _, _)) in steps.iter().enumerate().rev() {
                if let Some(stage) = self.cache.stages.get(h) {
                    g = stage.mesh.clone();
                    start = i + 1;
                    break;
                }
            }
            if start == 0 {
                let mut table = polykeel_mesh::ProvenanceTable::default();
                let mut remap = Vec::with_capacity(g.provenance.len());
                for mut record in g.provenance.records().iter().cloned() {
                    record.owner = id.clone();
                    remap.push(table.intern(record)?);
                }
                let owned = Arc::make_mut(&mut g);
                for face in &mut owned.mesh.faces {
                    face.provenance = *remap
                        .get(face.provenance.0 as usize)
                        .ok_or_else(|| error(DiagnosticCode::ProvenanceIncomplete, id))?;
                }
                for origin in owned.vertex_provenance.values_mut() {
                    *origin = *remap
                        .get(origin.0 as usize)
                        .ok_or_else(|| error(DiagnosticCode::ProvenanceIncomplete, id))?;
                }
                owned.provenance = table;
                if !p.anchors.is_empty() {
                    bind(Arc::make_mut(&mut g), id, &p)?;
                }
                if p.material.is_some() {
                    for f in &mut Arc::make_mut(&mut g).mesh.faces {
                        f.material_slot = slot.clone();
                    }
                }
            }
            for (h, op, attach_now, transform) in steps.iter().copied().skip(start) {
                if attach_now {
                    attach(Arc::make_mut(&mut g), id, variant, &uv).map_err(PartError::at(op))?;
                }
                let stack = modifiers::Stack {
                    legacy_snapshot: self.inputs.legacy_snapshot,
                    id,
                    part: &p,
                    transform,
                    poses: &self.poses,
                    source: &self.doc.nodes[&p.geometry],
                    revision: self.inputs.revision,
                    profile,
                    cache: self.cache,
                };
                let report = stack
                    .apply(Arc::make_mut(&mut g), op, self.summary)
                    .map_err(PartError::at(op))?;
                if modifiers::changes_geometry(op) {
                    self.summary.recomputed_geometry += 1;
                }
                self.cache.stages.insert(
                    h,
                    cache::CachedStage {
                        mesh: g.clone(),
                        report,
                    },
                );
            }
            if pending {
                attach(Arc::make_mut(&mut g), id, variant, &uv)?;
            }
            for o in &p.material_overrides {
                let ids = selector::Context {
                    part: id,
                    node: &p.geometry,
                    tags: &p.tags,
                    m: &g,
                }
                .local(&o.selector, p.transform)?;
                let out = Arc::make_mut(&mut g);
                if o.selector.domain == SelectorDomain::Part && !ids.is_empty() {
                    for f in &mut out.mesh.faces {
                        f.material_slot = o.material.clone();
                    }
                } else if matches!(
                    o.selector.domain,
                    SelectorDomain::Face | SelectorDomain::Feature | SelectorDomain::FaceGroup
                ) {
                    for i in ids {
                        out.mesh.faces[i as usize].material_slot = o.material.clone();
                    }
                }
            }
            // Triangulation is deferred until after the stack, including cached prefixes.
            let surface_error = |cause| PartError {
                cause,
                modifier: p
                    .modifiers
                    .iter()
                    .rfind(|op| modifiers::changes_geometry(op))
                    .map(|op| op.id().clone()),
            };
            let mesh = Arc::new(k::surface_trimesh(&g).map_err(surface_error)?);
            mesh.validate().map_err(surface_error)?;
            let geometry_hash = mesh.geometry_hash()?;
            let topology_hash = mesh.topology_hash();
            let old = self.cache.parts.get(id).map(|(_, part)| part);
            let control_surface = if Arc::ptr_eq(&control, &g)
                || (p.modifiers.is_empty()
                    && p.uv_attachments.is_empty()
                    && p.material_overrides.is_empty())
            {
                mesh.clone()
            } else if let Some(prev) = old.filter(|prev| Arc::ptr_eq(&control, &prev.control)) {
                prev.control_surface.clone()
            } else {
                Arc::new(k::surface_trimesh(&control)?)
            };
            let mut placed =
                if let Some(prev) = old.filter(|part| part.geometry_hash == geometry_hash) {
                    let mut q = prev.placed.clone();
                    q.mesh = mesh.clone();
                    q.material_slot = slot.clone();
                    q
                } else {
                    PlacedPart::new(key(id), mesh.clone(), p.transform, slot.clone())?
                };
            placed.anchors = g.anchors.clone();
            let uv_status = if g.external_uvs.is_empty() {
                UvBindingStatus::None
            } else if mesh.corner_uvs.keys().any(|s| s.ends_with(".transformed")) {
                UvBindingStatus::Derived
            } else {
                UvBindingStatus::Attached
            };
            let snapshot_hash = element_hash(geometry_hash, g.loose_edges.iter().copied())?;
            EvaluatedPart {
                node: p.geometry.clone(),
                control,
                selection_mesh: Arc::new(polykeel_mesh::EditableMesh::from_shared(g.clone())?),
                evaluated: g,
                control_hash: control_surface.geometry_hash()?,
                control_surface,
                mesh,
                geometry_hash,
                topology_hash,
                snapshot_hash,
                material: MaterialDef::default(),
                materials: BTreeMap::new(),
                placed,
                instance: None,
                variant,
                tier: DetailTier::Detailed,
                uv_status,
            }
        };
        if let Some(copies) = self.copies.get(id) {
            modifiers::check_tile_instances(
                id,
                copies,
                steps.iter().filter_map(|(h, op, _, pose)| {
                    self.cache
                        .stages
                        .get(h)
                        .map(|stage| (*op, &stage.mesh.mesh, *pose))
                }),
            )?;
        }
        // Replay measurements for cached prefixes, in stack order.
        for (h, op, _, _) in steps {
            match self.cache.stages.get(&h).and_then(|stage| stage.report) {
                Some(cache::StageReport::Projection(counts)) => {
                    let total = self.summary.projection.get_or_insert_default();
                    total.projected += counts.projected;
                    total.kept_on_miss += counts.kept_on_miss;
                }
                Some(cache::StageReport::Edit(effect)) => self.summary.edits.push(EditReport {
                    part: id.clone(),
                    modifier: op.id().clone(),
                    effect,
                }),
                None => {}
            }
        }
        part.tier = p.detail_tier.unwrap_or(DetailTier::Detailed);
        part.placed.detail_tier = name(part.tier);
        part.placed.variant = name(variant);
        part.placed.tags = p.tags;
        part.placed.set_transform(p.transform)?;
        part.material = mat;
        part.materials.clear();
        for used in part.mesh.face_materials.iter().collect::<BTreeSet<_>>() {
            if used != &slot {
                part.materials
                    .insert(used.clone(), self.resolve_slot(&p.geometry, used)?);
            }
        }
        self.cache.parts.insert(id.clone(), (hash, part));
        self.parts.insert(id.clone());
        Ok(())
    }
}

impl Inputs {
    pub fn build(
        &self,
        doc: &SceneDocument,
        cache: &mut Cache,
    ) -> Result<(WorldAssembly, EvalSummary)> {
        let start = std::time::Instant::now();
        let mut s = EvalSummary::default();
        let mut refs = Vec::new();
        let mut build = Build {
            doc,
            base: &self.base,
            inputs: self,
            cache,
            summary: &mut s,
            settings: &Settings::default(),
            done: BTreeSet::new(),
            parts: BTreeSet::new(),
            stages: BTreeSet::new(),
            poses: BTreeMap::new(),
            copies: BTreeMap::new(),
            prefix: false,
        };
        let world = build.world(&mut refs, &mut BTreeMap::new())?;
        for p in world.parts.values() {
            s.total_vertices += p.mesh.positions.len();
            s.total_triangles += p.mesh.indices.len();
        }
        s.elapsed_ms = start.elapsed().as_secs_f64() * 1000.;
        Ok((world, s))
    }
}
impl Build<'_> {
    fn resolve_edit_poses(&mut self) -> Result<()> {
        let moving = self
            .doc
            .relations
            .values()
            .filter_map(placement::moved_part)
            .collect::<BTreeSet<_>>();
        if moving.is_empty() {
            return Ok(());
        }
        let mut affected = BTreeSet::new();
        let mut projections = vec![];
        for (id, p) in &self.doc.parts {
            if !p
                .modifiers
                .iter()
                .chain(
                    p.variants
                        .values()
                        .flat_map(|v| v.modifiers.iter().flatten()),
                )
                .any(world_edit)
            {
                continue;
            }
            let Some(p) = self.settings.part(self.doc, id, p) else {
                continue;
            };
            for op in p.modifiers.iter().filter(|op| world_edit(op)) {
                affected.insert(id.clone());
                if let ModifierDef::TransferSurface { source_part, .. } = op {
                    affected.insert(source_part.clone());
                    projections.push((key(id), key(source_part)));
                }
                if let ModifierDef::ProjectVertices { target_parts, .. } = op {
                    for target in target_parts.iter().filter(|t| *t != id) {
                        affected.insert(target.clone());
                        projections.push((key(id), key(target)));
                    }
                }
            }
        }
        affected.retain(|id| moving.contains(id));
        if affected.is_empty() {
            return Ok(());
        }
        // Placement may need mesh bounds or anchors. Solve against private stack
        // prefixes and keep only the transforms needed by world-space edits.
        let mut preliminary = Build {
            doc: self.doc,
            base: self.base,
            inputs: self.inputs,
            cache: &mut self.cache.clone(),
            summary: &mut EvalSummary::default(),
            settings: self.settings,
            done: BTreeSet::new(),
            parts: BTreeSet::new(),
            stages: BTreeSet::new(),
            poses: BTreeMap::new(),
            copies: BTreeMap::new(),
            prefix: true,
        }
        .assemble()?;
        // Include projection links in the solved placement graph. The IR has
        // already rejected cycles involving only geometry and projection nodes.
        let children = &mut preliminary.scene.relations.dependents;
        for (source, target) in projections {
            let mut todo = vec![source.clone()];
            let mut seen = BTreeSet::new();
            while let Some(p) = todo.pop() {
                if p == target {
                    return Err(error(
                        DiagnosticCode::ModifierCycleDetected,
                        format!(
                            "projection and placement cycle: {} -> {}",
                            source.part_id, target.part_id
                        ),
                    ));
                }
                if seen.insert(p.clone()) {
                    todo.extend(children.get(&p).into_iter().flatten().cloned());
                }
            }
            children.entry(target).or_default().insert(source);
        }
        for id in affected {
            self.poses
                .insert(id.clone(), preliminary.part(id.as_str())?.placed.transform);
        }
        Ok(())
    }

    fn assemble(&mut self) -> Result<WorldAssembly> {
        let doc = self.doc;
        let mut world = WorldAssembly::default();
        if !self.prefix {
            for (id, instance) in &doc.instances {
                self.copies
                    .entry(&instance.part)
                    .or_default()
                    .push((id, instance));
            }
        }
        for id in doc.parts.keys() {
            self.part(id)?;
        }
        for id in &self.parts {
            world
                .parts
                .insert(id.to_string(), self.cache.parts[id].1.clone());
        }
        self.cache.parts.retain(|id, _| self.parts.contains(id));
        self.cache.nodes.retain(|id, _| self.done.contains(id));
        world.preview_only = self.done.iter().any(|id| {
            matches!(
                doc.nodes[id],
                NodeOp::Checkpoint {
                    profile: CheckpointProfile::Preview,
                    ..
                }
            )
        });
        self.cache.stages.retain(|h, _| self.stages.contains(h));
        for (id, instance) in &doc.instances {
            let Some((_, part)) = self.cache.parts.get(&instance.part) else {
                continue;
            };
            let mut p = part.clone();
            p.instance = Some(id.clone());
            p.placed.key.scene_instance = Some(SceneInstanceId::new(id.as_str())?);
            p.placed.set_transform(instance.transform)?;
            if let Some(m) = &instance.material {
                // An instance replaces only its inherited base slot.
                let base = &p.placed.material_slot;
                if m != base && p.mesh.face_materials.contains(base) {
                    for slot in &mut Arc::make_mut(&mut p.mesh).face_materials {
                        if slot == base {
                            *slot = m.clone();
                        }
                    }
                    p.placed.mesh = p.mesh.clone();
                    for face in &mut Arc::make_mut(&mut p.evaluated).mesh.faces {
                        if &face.material_slot == base {
                            face.material_slot = m.clone();
                        }
                    }
                }
                p.placed.material_slot = m.clone();
                p.material = material(doc, m, self.base)?;
            }
            if let Some(tags) = &instance.tags {
                p.placed.tags = tags.clone();
            }
            world.parts.insert(format!("{}/{id}", instance.part), p);
        }
        placement::solve(doc, &mut world, !self.prefix)?;
        Ok(world)
    }

    fn world(
        &mut self,
        stack: &mut Vec<PathBuf>,
        sources: &mut BTreeMap<PathBuf, (ContentHash, Arc<[u8]>)>,
    ) -> Result<WorldAssembly> {
        let doc = self.doc;
        if !self.inputs.legacy_snapshot {
            doc.require_modeling_scope()?;
        }
        self.resolve_edit_poses()?;
        let mut world = self.assemble()?;
        for (id, pose) in &self.poses {
            let placed = &world.part(id.as_str())?.placed;
            if !placed.matrix().abs_diff_eq(pose.matrix()?, 1e-9) {
                return Err(error(
                    DiagnosticCode::ModifierCycleDetected,
                    format!("world edit changes placement of {id}; use an explicit transform"),
                ));
            }
        }
        let mut used = BTreeSet::new();
        let mut supports = vec![];
        // Share only within this invocation. A new build still observes disk
        // changes, and recursion checks always use the same active ancestry.
        let mut paths = BTreeMap::<&str, PathBuf>::new();
        let mut repeated = BTreeMap::<ContentHash, WorldAssembly>::new();
        let mut remaining = BTreeMap::<&str, usize>::new();
        for r in doc.references.values().filter(|r| r.local.is_none()) {
            *remaining.entry(&r.resource).or_default() += 1;
        }
        for (id, r) in &doc.references {
            if !self
                .settings
                .enabled(doc, |l| l.references.iter().flatten().any(|v| v == id))
            {
                continue;
            }
            let settings = Settings::from_reference(r);
            let (path, base, content, bytes) = if let Some(local) = &r.local {
                (PathBuf::new(), self.base, digest(local)?, None)
            } else {
                let res = resource(doc, &r.resource)?;
                let path = paths
                    .entry(&res.uri)
                    .or_insert_with(|| prefab::resolve(self.base, &res.uri))
                    .clone();
                if !sources.contains_key(&path) {
                    let bytes = prefab::bytes(self.inputs, &path)?;
                    sources.insert(path.clone(), (ContentHash::from_bytes(&bytes), bytes));
                }
                let (h, data) = &sources[&path];
                if res.hash.is_some_and(|expected| expected != *h) {
                    return Err(invalid(format!("resource digest mismatch: {}", res.uri)));
                }
                (path, self.base, *h, Some(data.clone()))
            };
            if (!path.as_os_str().is_empty() && stack.contains(&path)) || stack.len() >= 64 {
                return Err(error(
                    DiagnosticCode::SceneReferenceCycle,
                    format!("{stack:?} -> {}", path.display()),
                ));
            }
            stack.push(path.clone());
            let base = path.parent().unwrap_or(base);
            let origin = digest(&(&path, r.local.as_ref().map(|_| id), &settings))?;
            let hash = digest(&(origin, content, &r.overrides))?;
            used.insert(hash);
            let reuse = remaining.get_mut(r.resource.as_str()).is_some_and(|n| {
                *n -= 1;
                *n != 0
            });
            let sub = if let Some(shared) = repeated.get(&hash) {
                self.summary.cached_references.push(id.to_string());
                shared.clone()
            } else {
                let (child, mut cache) = if let Some((d, c)) = self.cache.refs.get(&hash) {
                    self.summary.cached_references.push(id.to_string());
                    (d.clone(), (**c).clone())
                } else {
                    let mut d = match bytes {
                        Some(data) => {
                            SceneDocument::parse_json(std::str::from_utf8(&data).map_err(invalid)?)?
                        }
                        None => *r.local.clone().unwrap(),
                    };
                    for item in &r.overrides {
                        prefab::overlay(&mut d, item, r.variant)?;
                    }
                    for layer in r.active_layers.iter().flatten() {
                        if !d.layers.contains_key(layer) {
                            return Err(invalid(format!(
                                "unknown layer {layer} on reference {id}"
                            )));
                        }
                    }
                    d.validate_references()?;
                    self.summary.recomputed_references.push(id.to_string());
                    // Inputs and modifier stages are content keyed. Seed changed
                    // placements from the same source, even across a changed override.
                    let seed = self
                        .cache
                        .ref_origins
                        .get(&origin)
                        .and_then(|h| self.cache.refs.get(h))
                        .map(|(_, c)| (**c).clone())
                        .unwrap_or_default();
                    (Arc::new(d), seed)
                };
                self.cache.ref_origins.insert(origin, hash);
                let sub = Build {
                    doc: &child,
                    base,
                    inputs: self.inputs,
                    cache: &mut cache,
                    summary: self.summary,
                    settings: &settings,
                    done: BTreeSet::new(),
                    parts: BTreeSet::new(),
                    stages: BTreeSet::new(),
                    poses: BTreeMap::new(),
                    copies: BTreeMap::new(),
                    prefix: false,
                }
                .world(stack, sources)?;
                self.cache.refs.insert(hash, (child, Arc::new(cache)));
                if reuse && r.overrides.is_empty() {
                    repeated.insert(hash, sub.clone());
                }
                sub
            };
            stack.pop();
            world.preview_only |= sub.preview_only;
            let mut remap = BTreeMap::new();
            for (local, mut p) in sub.parts {
                let old = &sub.scene.parts[&p.placed.key];
                let prefix = if let Some(inner) = &old.key.scene_instance {
                    SceneInstanceId::new(format!("{id}.{inner}"))?
                } else {
                    id.clone()
                };
                p.placed.key.scene_instance = Some(prefix);
                remap.insert(old.key.clone(), p.placed.key.clone());
                let matrix = r.transform.matrix()? * old.matrix();
                let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
                let transform = Transform3 {
                    translation,
                    rotation: rotation.normalize(),
                    scale,
                };
                if !transform.matrix()?.abs_diff_eq(matrix, 1e-8) {
                    return Err(invalid("reference transform introduces shear"));
                }
                p.placed.set_transform(transform)?;
                p.placed.tags.extend(r.tags.iter().flatten().cloned());
                let address = format!("{id}/{local}");
                if world.parts.insert(address.clone(), p).is_some() {
                    return Err(invalid(format!("duplicate path {address}")));
                }
            }
            for (part, target) in sub.attachments {
                world
                    .attachments
                    .insert((remap[&part].clone(), remap[&target].clone()));
            }
            for (p, set) in sub.scene.relations.supports {
                for support in set {
                    supports.push((remap[&p].clone(), remap[&support].clone()));
                }
            }
        }
        self.cache.refs.retain(|h, _| used.contains(h));
        self.cache.ref_origins.retain(|_, h| used.contains(h));
        if !used.is_empty() {
            let mut scene =
                spatial::SceneAssembly::new(world.parts.values().map(|p| p.placed.clone()))?;
            scene.relations = world.scene.relations;
            for (part, support) in supports {
                scene.relations.add_support(&part, &support);
            }
            world.scene = scene;
        }
        world.bounds = world
            .scene
            .parts
            .values()
            .map(|p| p.world_aabb)
            .reduce(Aabb3::union);
        Ok(world)
    }
}
