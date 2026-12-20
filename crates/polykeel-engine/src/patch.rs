use super::*;
pub fn part<'a>(doc: &'a mut SceneDocument, id: &PartId) -> Result<&'a mut PartDef> {
    doc.parts
        .get_mut(id)
        .ok_or_else(|| invalid(format!("unknown part {id}")))
}
pub fn stack(p: &mut PartDef) -> &mut Vec<ModifierDef> {
    p.variants
        .get_mut(&p.variant.unwrap_or(Variant::Default))
        .and_then(|v| v.modifiers.as_mut())
        .unwrap_or(&mut p.modifiers)
}
pub fn attachments(p: &mut PartDef, v: Option<Variant>) -> &mut UvAttachments {
    if let Some(v) = p
        .variants
        .get_mut(&v.or(p.variant).unwrap_or(Variant::Default))
    {
        v.uv_attachments
            .get_or_insert_with(|| p.uv_attachments.clone())
    } else {
        &mut p.uv_attachments
    }
}
pub fn position(s: &[ModifierDef], id: &ModifierId) -> Result<usize> {
    s.iter()
        .position(|m| m.id() == id)
        .ok_or_else(|| invalid(format!("missing modifier {id}")))
}
fn insert(
    s: &mut Vec<ModifierDef>,
    m: ModifierDef,
    index: Option<u32>,
    before: &Option<ModifierId>,
    after: &Option<ModifierId>,
) -> Result<()> {
    let i = if let Some(id) = before {
        position(s, id)?
    } else if let Some(id) = after {
        position(s, id)? + 1
    } else {
        index.map_or(s.len(), |i| i as usize)
    };
    if i > s.len() {
        return Err(invalid("modifier index out of range"));
    }
    s.insert(i, m);
    Ok(())
}
pub(crate) fn apply(
    doc: &mut SceneDocument,
    req: &PatchRequest,
    inputs: &mut eval::Inputs,
    cache: &mut cache::Cache,
    events: &mut prefab::Changes,
) -> Result<()> {
    use PatchOp::*;
    for op in &req.ops {
        match op {
            SetParameter {
                parameter, value, ..
            } => {
                doc.parameters.insert(parameter.clone(), value.clone());
            }
            ReplaceNode { node, value, .. } => {
                doc.nodes.insert(node.clone(), *value.clone());
            }
            AddPart {
                part: id, value, ..
            } => {
                doc.parts.insert(id.clone(), *value.clone());
            }
            RemovePart { part: id, .. } => {
                doc.parts.remove(id);
            }
            InsertModifier {
                part: id,
                modifier,
                index,
                before,
                after,
                ..
            } => insert(
                stack(part(doc, id)?),
                *modifier.clone(),
                *index,
                before,
                after,
            )?,
            MoveModifier {
                part: id,
                modifier_id,
                index,
                before,
                after,
                ..
            } => {
                let s = stack(part(doc, id)?);
                let m = s.remove(position(s, modifier_id)?);
                insert(s, m, *index, before, after)?;
            }
            SetModifierParameter {
                part: id,
                modifier_id,
                ..
            }
            | SetModifierEnabled {
                part: id,
                modifier_id,
                ..
            }
            | ReplaceModifier {
                part: id,
                modifier_id,
                ..
            }
            | RemoveModifier {
                part: id,
                modifier_id,
                ..
            }
            | SetMask {
                part: id,
                modifier_id,
                ..
            } => {
                let s = stack(part(doc, id)?);
                let pos = position(s, modifier_id)?;
                let mut m = serde_json::to_value(&s[pos]).map_err(invalid)?;
                match op {
                    ReplaceModifier { modifier, .. } => {
                        s[pos] = *modifier.clone();
                        continue;
                    }
                    RemoveModifier { .. } => {
                        s.remove(pos);
                        continue;
                    }
                    SetModifierEnabled { enabled, .. } => m["enabled"] = json!(enabled),
                    SetMask { mask, .. } => m["mask"] = json!(mask),
                    SetModifierParameter {
                        path,
                        value,
                        params,
                        ..
                    } => {
                        for (k, v) in path.iter().zip(value).chain(params.iter().flatten()) {
                            m[name(k)] = v.clone();
                        }
                    }
                    _ => unreachable!(),
                }
                s[pos] = serde_json::from_value(m).map_err(invalid)?;
            }
            SetLayer { layer, enabled, .. } => {
                doc.layers
                    .get_mut(layer)
                    .ok_or_else(|| invalid("unknown layer"))?
                    .enabled = *enabled
            }
            Override { .. }
            | ApplyOverride { .. }
            | RevertOverride { .. }
            | Unpack { .. }
            | UnpackAll { .. }
            | EditGroup { .. }
            | MakeUnique { .. }
            | CreateVariant { .. } => prefab::apply(doc, req, op, inputs, events)?,
            SetReference {
                reference, value, ..
            } => {
                doc.references.insert(reference.clone(), value.clone());
            }
            RemoveReference { reference, .. } => doc.remove_reference(reference)?,
            SetVariant {
                part: id, variant, ..
            } => part(doc, id)?.variant = Some(*variant),
            SetTransform {
                part: id,
                transform,
                ..
            } => {
                let t = &mut part(doc, id)?.transform;
                if let Some(v) = transform.translation {
                    t.translation = v
                }
                if let Some(v) = transform.rotation_xyzw {
                    t.rotation = v
                }
                if let Some(v) = transform.scale {
                    t.scale = v
                }
                t.matrix()?;
            }
            SetAnchor {
                part: id,
                anchor,
                value,
                ..
            } => {
                part(doc, id)?.anchors.insert(anchor.clone(), value.clone());
            }
            SetMaterial {
                part: id, material, ..
            } => {
                let p = part(doc, id)?;
                if let Some(v) = p.variants.get_mut(&p.variant.unwrap_or(Variant::Default)) {
                    v.material = Some(material.clone());
                } else {
                    p.material = Some(material.clone());
                }
            }
            SetTexture {
                material,
                slot,
                texture,
                ..
            } => {
                doc.materials
                    .get_mut(material)
                    .ok_or_else(|| invalid("unknown material"))?
                    .textures
                    .insert(*slot, texture.clone());
            }
            SetRelation {
                relation, value, ..
            } => {
                doc.relations.insert(relation.clone(), *value.clone());
            }
            RemoveRelation { relation, .. } => {
                if doc.relations.remove(relation).is_none() {
                    return Err(invalid("unknown relation"));
                }
            }
            ReplaceAsset {
                resource, value, ..
            } => {
                doc.resources.insert(resource.clone(), value.clone());
            }
            SetCheck { check, value, .. } => {
                doc.checks.insert(check.clone(), value.clone());
            }
            SetCamera { camera, value, .. } => {
                doc.cameras.insert(camera.clone(), value.clone());
            }
            AttachUv {
                part: id,
                variant,
                channel,
                resource,
                ..
            } => {
                attachments(part(doc, id)?, *variant).insert(channel.clone(), resource.clone());
            }
            DetachUv {
                part: id,
                variant,
                channel,
                ..
            } => {
                if attachments(part(doc, id)?, *variant)
                    .remove(channel)
                    .is_none()
                {
                    return Err(invalid("channel is not attached"));
                }
            }
            FreezeModifiers {
                part,
                through,
                checkpoint_id,
                retain_recipe,
                profile,
                ..
            } => checkpoint::Freeze {
                part,
                through,
                id: checkpoint_id,
                retain: *retain_recipe,
                profile: *profile,
            }
            .apply(doc, inputs, cache)?,
            CollapseModifiers {
                part,
                through,
                checkpoint_id,
                confirm_destructive,
                ..
            } => {
                if !confirm_destructive {
                    return Err(invalid("explicit confirmation required"));
                }
                checkpoint::Freeze {
                    part,
                    through,
                    id: checkpoint_id,
                    retain: false,
                    profile: CheckpointProfile::Final,
                }
                .apply(doc, inputs, cache)?;
            }
            ThawCheckpoint {
                part,
                checkpoint_id,
                ..
            } => checkpoint::thaw(doc, &inputs.base, part, checkpoint_id)?,
        }
    }
    doc.validate_references()
}
impl Session {
    pub fn preview_session(&self) -> Result<Session> {
        let mut copy = Session::new();
        copy.load_inline(
            self.document()?.clone(),
            Some(self.inputs.base.clone()),
            false,
            None,
        )?;
        copy.inputs = self.inputs.clone();
        copy.cache = self.cache.clone();
        copy.world = self.world.clone();
        Ok(copy)
    }
    pub fn expand_compact(&self, req: &CompactPatchRequest) -> Result<PatchRequest> {
        if self.is_indexed() {
            let mut patch = lower_compact_patch(req)?;
            for (i, op) in patch.ops.iter_mut().enumerate() {
                if let PatchOp::InsertModifier { modifier, .. } = op {
                    if let ModifierDef::SoftMove { id, .. } = modifier.as_mut() {
                        *id = ModifierId::new(format!("soft_move.{}.{}", req.r.0, i))?;
                    }
                }
            }
            return Ok(patch);
        }
        lower_compact_patch_in_scene(req, self.document()?)
    }
    pub fn patch_compact(
        &mut self,
        req: CompactPatchRequest,
        artifact_dir: Option<&Path>,
    ) -> Result<PatchResult> {
        // Lowering reserves modifier IDs against the base scene. A retry must
        // not reserve new IDs against the already-mutated stack.
        let mut req = req;
        req.response_mode = ResponseMode::Compact;
        let hash = digest(&req)?;
        if let Some(previous) = self.compact_ops.get(&req.id) {
            if *previous != hash {
                return Err(error(DiagnosticCode::OperationIdConflict, &req.id));
            }
            return Ok(self.ops[&req.id].1.clone());
        }
        let expanded = self.expand_compact(&req)?;
        let result = self.patch(expanded, artifact_dir)?;
        self.compact_ops.insert(req.id, hash);
        Ok(result)
    }
    pub fn patch(&mut self, req: PatchRequest, artifact_dir: Option<&Path>) -> Result<PatchResult> {
        if self.inputs.legacy_snapshot {
            return Err(invalid(
                "legacy snapshot is read-only. Export a separate GLB first",
            ));
        }
        let hash = req.canonical_hash();
        if let Some((prev, result)) = self.ops.get(&req.operation_id) {
            if *prev == hash {
                return Ok(result.clone());
            }
            return Err(error(
                DiagnosticCode::OperationIdConflict,
                &req.operation_id,
            ));
        }
        if req.base_revision != self.revision {
            return Err(error(
                DiagnosticCode::RevisionConflict,
                format!("base {} current {}", req.base_revision.0, self.revision.0),
            ));
        }
        if req.schema_version != 1 || req.operation_id.is_empty() || req.ops.is_empty() {
            return Err(invalid("invalid patch envelope"));
        }
        if self.indexed.is_some() {
            let mut result = self.patch_indexed(&req, hash)?;
            self.observe_patch(&mut result, req.inspect, artifact_dir);
            self.ops.insert(req.operation_id, (hash, result.clone()));
            return Ok(result);
        }
        req.validate_references(self.document()?)?;
        // A source edit can remove the target of a saved override. Recovery
        // must work even when that previous revision can no longer be built.
        let recovering = self.world.is_none()
            && req
                .ops
                .iter()
                .all(|op| matches!(op, PatchOp::RevertOverride { .. }));
        let before = if recovering && self.ensure().is_err() {
            Snapshot {
                doc: self.doc.clone().unwrap(),
                world: Arc::new(WorldAssembly::default()),
                revision: self.revision,
                diagnostics: self.diagnostics.clone(),
            }
        } else {
            self.ensure()?;
            self.snapshot()?
        };
        let mut doc = (*before.doc).clone();
        let mut cache = self.cache.clone();
        let mut inputs = self.inputs.clone();
        let mut changes = prefab::Changes::default();
        apply(&mut doc, &req, &mut inputs, &mut cache, &mut changes)?;
        let events = changes.finish(&inputs, &doc)?;
        let (world, summary) = inputs.build(&doc, &mut cache)?;
        inputs.guard_sources()?;
        let mut changed = BTreeSet::new();
        for id in doc.parts.keys().chain(before.doc.parts.keys()) {
            let p = world.parts.get(id.as_str());
            let q = before.world.parts.get(id.as_str());
            if doc.parts.get(id) != before.doc.parts.get(id)
                || p.map(|p| (p.geometry_hash, p.placed.transform, &p.material))
                    != q.map(|p| (p.geometry_hash, p.placed.transform, &p.material))
                || summary.recomputed_parts.contains(id)
            {
                changed.insert(id.clone());
            }
        }
        let revision = Revision(self.revision.0 + 1);
        let mut affected = check::affected(&before, &doc, &world, &changed);
        let mut paths = BTreeSet::new();
        if !events.is_empty() {
            // Include siblings affected by an Apply, also after a layer switch.
            for (path, p) in before.world.parts.iter().chain(&world.parts) {
                if !path.contains('/') {
                    continue;
                }
                let old = before.world.parts.get(path);
                let new = world.parts.get(path);
                if !matches!((old,new),(Some(a),Some(b)) if a.geometry_hash==b.geometry_hash &&
                    a.placed.transform==b.placed.transform && a.placed.tags==b.placed.tags &&
                    a.placed.material_slot==b.placed.material_slot && a.material==b.material &&
                    a.materials==b.materials && a.variant==b.variant && a.tier==b.tier)
                {
                    changed.insert(p.placed.key.part_id.clone());
                    paths.insert(path);
                }
            }
            affected.extend(doc.checks.keys().cloned());
        }
        let mut result = PatchResult {
            schema_version: 1,
            scene_id: req.scene_id.clone(),
            base_revision: self.revision,
            new_revision: revision,
            operation_id: req.operation_id.clone(),
            applied: true,
            changed_parts: vec![],
            recomputed_nodes: summary.recomputed_nodes.clone(),
            recomputed_geometry: summary.recomputed_geometry,
            invalidated_checks: affected.iter().cloned().collect(),
            diagnostics: vec![],
            resolved_diagnostics: vec![],
            artifacts: vec![],
            extensions: Extensions::new(),
        };
        let compact_prefab = !events.is_empty() && req.response_mode == ResponseMode::Compact;
        if !events.is_empty() {
            if inputs
                .sources
                .keys()
                .any(|k| !self.inputs.sources.contains_key(k))
            {
                result.extensions.insert("source_edits".into(), json!(true));
            }
            let mut events = events;
            if compact_prefab && events.len() > 8 {
                result
                    .extensions
                    .insert("prefab_total".into(), json!(events.len()));
                events.truncate(8);
            }
            result
                .extensions
                .insert("prefab".into(), Value::Array(events));
        }
        if !summary.edits.is_empty() {
            result
                .extensions
                .insert("edits".into(), json!(summary.edits));
        }
        if let Some(counts) = summary.projection {
            result.extensions.insert("projection".into(), json!(counts));
        }
        if let Some(v) = &req.validate {
            let mut validation = v.clone();
            if validation.scope == ValidationScope::Affected {
                let mut ids = validation
                    .checks
                    .take()
                    .unwrap_or_else(|| doc.checks.keys().cloned().collect());
                ids.retain(|id| affected.contains(id));
                validation.checks = Some(ids);
            }
            let report = check::run(&doc, &world, revision, &validation, &inputs, &cache)?;
            result.diagnostics = report.diagnostics;
            if result
                .diagnostics
                .iter()
                .any(|d| v.reject_on.contains(&d.severity))
            {
                result.applied = false;
                result.new_revision = self.revision;
                self.ops.insert(req.operation_id, (hash, result.clone()));
                return Ok(result);
            }
            for d in &before.diagnostics {
                if let Some(id) = &d.diagnostic_id
                    && d.check_id
                        .as_ref()
                        .is_some_and(|c| report.checks_run.contains(c))
                    && !result
                        .diagnostics
                        .iter()
                        .any(|n| n.diagnostic_id.as_ref() == Some(id))
                {
                    result.resolved_diagnostics.push(id.clone());
                }
            }
        }
        // PartId excludes '/', so keep placement paths separately from source IDs.
        for op in &req.ops {
            let (PatchOp::SetReference { reference, .. }
            | PatchOp::RemoveReference { reference, .. }) = op
            else {
                continue;
            };
            if before.doc.references.get(reference) == doc.references.get(reference) {
                continue;
            }
            let prefix = format!("{reference}/");
            for assembly in [before.world.as_ref(), &world] {
                for (path, part) in assembly
                    .parts
                    .range(prefix.clone()..)
                    .take_while(|(path, _)| path.starts_with(&prefix))
                {
                    if part.placed.key.scene_instance.is_some() {
                        changed.insert(part.placed.key.part_id.clone());
                        paths.insert(path);
                    }
                }
            }
        }
        result.changed_parts = changed.into_iter().collect();
        if !paths.is_empty() {
            let count = paths.len();
            let limit = if compact_prefab && count > 8 {
                result
                    .extensions
                    .insert("invalidated_total".into(), json!(count));
                8
            } else {
                count
            };
            result.extensions.insert(
                "invalidated_parts".into(),
                Value::Array(
                    paths
                        .into_iter()
                        .take(limit)
                        .map(|path| json!(path))
                        .collect(),
                ),
            );
        }
        let mut retained = before
            .diagnostics
            .iter()
            .filter(|d| {
                d.check_id.as_ref().is_some_and(|c| {
                    !affected.contains(c)
                        && req.validate.as_ref().is_none_or(|v| {
                            v.scope == ValidationScope::Affected
                                || v.checks.as_ref().is_some_and(|checks| !checks.contains(c))
                        })
                })
            })
            .cloned()
            .collect::<Vec<_>>();
        for d in &mut retained {
            d.revision = revision;
        }
        retained.extend(result.diagnostics.iter().cloned());
        self.previous = Some(before);
        self.doc = Some(Arc::new(doc));
        self.cache = cache;
        self.world = Some(Arc::new(world));
        self.last = Some(summary);
        self.diagnostics = retained;
        self.revision = revision;
        self.inputs = inputs;
        self.inputs.revision = revision;
        self.observe_patch(&mut result, req.inspect, artifact_dir);
        self.ops.insert(req.operation_id, (hash, result.clone()));
        Ok(result)
    }
}

impl Session {
    // Observation follows the atomic commit. A failed capture never retries the mutation.
    fn observe_patch(
        &mut self,
        result: &mut PatchResult,
        inspect: Option<InspectRequest>,
        artifact_dir: Option<&Path>,
    ) {
        if let Some(inspect) = inspect {
            match self.capture_request(inspect, artifact_dir) {
                Ok(out) => {
                    result
                        .extensions
                        .insert("cameras".into(), json!(out.cameras));
                    result.artifacts = out.artifacts;
                }
                Err(e) => result
                    .diagnostics
                    .push(check::inspect_error(self.revision, e)),
            }
        }
    }
}
