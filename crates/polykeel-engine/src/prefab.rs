//! Sparse scene edits. No source is written during evaluation or a patch.
use super::*;
mod fields;
mod publish;
pub(crate) use fields::overlay;
use fields::{matches as within, put, reference, source_field, split};

pub(crate) fn resolve(base: &Path, uri: &str) -> PathBuf {
    normalized(&base.join(uri))
}

// A registered source may have no file on disk. Canonicalize its existing
// ancestor too, since Windows canonical paths use a distinct verbatim prefix.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    for parent in path.ancestors() {
        if let Ok(dir) = parent.canonicalize()
            && let Ok(tail) = path.strip_prefix(parent)
        {
            return if tail.as_os_str().is_empty() {
                dir
            } else {
                dir.join(tail)
            };
        }
    }
    path.to_path_buf()
}

#[derive(Clone)]
pub(crate) struct SourceEdit {
    original: Option<ContentHash>,
    data: Arc<[u8]>,
}

pub(crate) fn bytes(inputs: &eval::Inputs, path: &Path) -> Result<Arc<[u8]>> {
    if let Some(edit) = inputs.sources.get(path) {
        return Ok(edit.data.clone());
    }
    match inputs.files.get(path) {
        Some(data) => Ok(data.clone()),
        None => Ok(Arc::from(read(path)?)),
    }
}

fn parse(data: &[u8]) -> Result<SceneDocument> {
    let doc = SceneDocument::parse_json(std::str::from_utf8(data).map_err(invalid)?)?;
    doc.validate_references()?;
    Ok(doc)
}

fn linked(
    inputs: &eval::Inputs,
    doc: &SceneDocument,
    base: &Path,
    r: &SceneReferenceDef,
) -> Result<(PathBuf, ContentHash, SceneDocument)> {
    let res = resource(doc, &r.resource)?;
    let path = resolve(base, &res.uri);
    let data = bytes(inputs, &path)?;
    let hash = checked_hash(&data, res)?;
    Ok((path, hash, parse(&data)?))
}

fn load(
    inputs: &eval::Inputs,
    doc: &SceneDocument,
    base: &Path,
    r: &SceneReferenceDef,
) -> Result<(SceneDocument, PathBuf)> {
    if let Some(child) = &r.local {
        return Ok(((**child).clone(), base.to_path_buf()));
    }
    let (path, _, source) = linked(inputs, doc, base, r)?;
    Ok((source, path.parent().unwrap_or(base).to_owned()))
}

fn conflict(msg: impl std::fmt::Display) -> PolykeelError {
    error(DiagnosticCode::RevisionConflict, msg)
}

fn store(
    inputs: &mut eval::Inputs,
    path: PathBuf,
    original: Option<ContentHash>,
    doc: &SceneDocument,
) -> Result<()> {
    doc.validate_references()?;
    let data = serde_json::to_vec_pretty(doc).map_err(invalid)?;
    let data: Arc<[u8]> = data.into();
    inputs
        .sources
        .entry(path)
        .and_modify(|edit| edit.data = data.clone())
        .or_insert(SourceEdit { original, data });
    Ok(())
}

fn path_id(target: &str) -> Result<SceneInstanceId> {
    SceneInstanceId::new(target)
        .map_err(|_| invalid("use edit_group for an owned child, or unpack its parent first"))
}

fn reference_mut<'a>(
    doc: &'a mut SceneDocument,
    target: &str,
) -> Result<&'a mut SceneReferenceDef> {
    doc.references
        .get_mut(&path_id(target)?)
        .ok_or_else(|| invalid(format!("missing reference {target}")))
}

fn owner<'a, 't>(
    mut doc: &'a mut SceneDocument,
    mut target: &'t str,
) -> Result<(&'a mut SceneDocument, &'t str)> {
    loop {
        let (id, tail) = split(target)?;
        if tail.is_empty() || reference(doc, id)?.local.is_none() {
            return Ok((doc, target));
        }
        doc = reference_mut(doc, id)?.local.as_mut().unwrap();
        target = tail;
    }
}

fn select(
    doc: &SceneDocument,
    target: &str,
    field: &Option<String>,
) -> Result<(String, Vec<PrefabOverride>)> {
    let (root, tail) = split(target)?;
    let r = reference(doc, root)?;
    let items: Vec<_> = r
        .overrides
        .iter()
        .filter(|o| {
            (tail.is_empty() || within(&o.target, tail))
                && field.as_ref().is_none_or(|v| *v == o.field)
        })
        .cloned()
        .collect();
    if items.is_empty() {
        return Err(invalid(format!("no matching override on {target}")));
    }
    Ok((root.into(), items))
}

fn remove(doc: &mut SceneDocument, root: &str, items: &[PrefabOverride]) -> Result<()> {
    let keys = items
        .iter()
        .map(|o| (&o.target, &o.field))
        .collect::<BTreeSet<_>>();
    reference_mut(doc, root)?
        .overrides
        .retain(|o| !keys.contains(&(&o.target, &o.field)));
    Ok(())
}

// Materialize just one level. A local group preserves its own identifiers,
// relations, checks, pivots, modifier stacks and layer choices.
fn unpack(
    inputs: &eval::Inputs,
    doc: &mut SceneDocument,
    base: &Path,
    target: &str,
    all: bool,
    depth: usize,
) -> Result<()> {
    if depth >= 64 {
        return Err(error(
            DiagnosticCode::SceneReferenceCycle,
            "unpack depth exceeded",
        ));
    }
    path_id(target)?;
    let r = reference(doc, target)?;
    if r.local.is_some() && !all {
        return Err(invalid("group is already local"));
    }
    let (mut child, dir) = load(inputs, doc, base, r)?;
    for item in &r.overrides {
        overlay(&mut child, item, r.variant)?
    }
    if all {
        let ids = child.references.keys().cloned().collect::<Vec<_>>();
        for id in ids {
            unpack(inputs, &mut child, &dir, id.as_str(), true, depth + 1)?;
        }
    }
    relocate(&mut child, &dir, base)?;
    let old = r.resource.clone();
    let r = reference_mut(doc, target)?;
    r.overrides.clear();
    r.resource.clear();
    r.local = Some(Box::new(child));
    prune(doc, &old);
    Ok(())
}

fn prune(doc: &mut SceneDocument, resource: &str) {
    if !doc.references.values().any(|r| r.resource == resource) {
        doc.resources.remove(resource);
    }
}

// Move a document between coordinate-independent file locations. Embedded
// resources are opaque, local groups resolve their paths in the owner's folder.
fn relocate(doc: &mut SceneDocument, from: &Path, to: &Path) -> Result<()> {
    if from == to {
        return Ok(());
    }
    fn rebase(uri: &mut String, from: &Path, to: &Path) -> Result<()> {
        if uri.starts_with("embedded:") {
            return Ok(());
        }
        let path = resolve(from, uri);
        *uri = publish::relative(&path, to)?;
        Ok(())
    }
    for res in doc.resources.values_mut() {
        rebase(&mut res.uri, from, to)?;
    }
    for tex in doc
        .materials
        .values_mut()
        .flat_map(|m| m.textures.values_mut())
    {
        if let Some(uri) = &mut tex.uri {
            rebase(uri, from, to)?;
        }
    }
    for r in doc.references.values_mut() {
        if let Some(local) = &mut r.local {
            relocate(local, from, to)?;
        }
    }
    Ok(())
}

fn fork(
    inputs: &mut eval::Inputs,
    doc: &mut SceneDocument,
    target: &str,
    name: &str,
    variant: bool,
) -> Result<Value> {
    path_id(target)?;
    SceneInstanceId::new(name)?;
    if doc.resources.contains_key(name) {
        return Err(invalid(format!("resource {name} already exists")));
    }
    let path = inputs.base.join(format!("{name}.json"));
    if path.exists() || inputs.files.contains_key(&path) || inputs.sources.contains_key(&path) {
        return Err(invalid(format!("source {name}.json already exists")));
    }
    let r = reference(doc, target)?;
    let original = r.resource.clone();
    let created = if variant {
        if r.local.is_some() {
            return Err(invalid("a variant requires a linked source"));
        }
        let mut link = r.clone();
        link.transform = Transform3::default();
        link.tags = None;
        serde_json::from_value(json!({
            "schema_version":1,"scene_id":name,"parts":{},"nodes":{},
            "resources":{(original.clone()):resource(doc,&original)?},"references":{"base":link}
        }))
        .map_err(invalid)?
    } else {
        let (mut child, dir) = load(inputs, doc, &inputs.base, r)?;
        for item in &r.overrides {
            overlay(&mut child, item, r.variant)?
        }
        relocate(&mut child, &dir, &inputs.base)?;
        child.scene_id = name.into();
        child
    };
    store(inputs, path, None, &created)?;
    let r = reference_mut(doc, target)?;
    r.resource = name.into();
    r.overrides.clear();
    r.local = None;
    if variant {
        r.active_layers = None;
        r.variant = None;
        r.detail_tier = None;
    }
    doc.resources.insert(name.into(), ResourceDef::prefab(name));
    // Retain the original as a reusable resource for future placements.
    Ok(json!({"target":target,"resource":name,"variant":variant}))
}

fn promote(
    inputs: &mut eval::Inputs,
    doc: &mut SceneDocument,
    target: &str,
    field: &Option<String>,
    to: &str,
    expected: Option<ContentHash>,
    applied: &mut Option<PathBuf>,
) -> Result<Value> {
    let (root, items) = select(doc, target, field)?;
    if !within(to, &root) || to.split('/').count() > 64 {
        return Err(invalid("to must name a reference on the selected path"));
    }
    let owner = reference(doc, &root)?;
    let mut current = doc as &SceneDocument;
    let mut next;
    let mut dir = inputs.base.clone();
    let mut ids = to.split('/').peekable();
    let mut address = String::new();
    let (path, hash, mut dest, variant) = loop {
        let id = ids
            .next()
            .ok_or_else(|| invalid("missing apply destination"))?;
        let r = reference(current, id)?;
        if !address.is_empty() {
            for inner in &r.overrides {
                let full = format!("{address}/{id}/{}", inner.target);
                if items.iter().any(|item| {
                    item.field == inner.field && full == format!("{root}/{}", item.target)
                }) {
                    return Err(conflict(format!(
                        "intermediate override masks {full}; apply to its owner {address} first"
                    )));
                }
            }
            address.push('/');
        }
        address.push_str(id);
        if r.local.is_some() {
            return Err(invalid("apply needs a linked source"));
        }
        if resource(current, &r.resource)?.hash.is_some() {
            return Err(conflict("cannot apply through a hash-pinned source"));
        }
        let (p, h, d) = linked(inputs, current, &dir, r)?;
        if ids.peek().is_none() {
            break (p, h, d, r.variant);
        }
        dir = p.parent().unwrap_or(&dir).to_owned();
        next = d;
        current = &next;
    };
    if expected.is_some_and(|h| h != hash) {
        return Err(conflict("source changed since preview"));
    }
    let base = path.parent().unwrap_or(&inputs.base);
    for item in &items {
        let full = format!("{root}/{}", item.target);
        let relative = full
            .strip_prefix(to)
            .and_then(|s| s.strip_prefix('/'))
            .ok_or_else(|| invalid(format!("{to} must own {full}")))?;
        let inherited = source_field(inputs, doc, &inputs.base, owner, &item.target, &item.field)?;
        if item.base_hash != Some(digest(&inherited)?) {
            return Err(conflict(format!(
                "source value changed at {full}.{}; review and re-override or revert",
                item.field
            )));
        }
        let (head, tail) = split(relative)?;
        if !tail.is_empty()
            && let Some(r) = dest.references.get(&SceneInstanceId::new(head)?)
        {
            let inner = source_field(inputs, &dest, base, r, tail, &item.field)?;
            let mut moved = item.clone();
            moved.target = tail.into();
            moved.base_hash = Some(digest(&inner)?);
            if r.local.is_some() {
                overlay(
                    &mut dest,
                    &PrefabOverride {
                        target: relative.into(),
                        ..item.clone()
                    },
                    variant,
                )?
            } else {
                put(reference_mut(&mut dest, head)?, moved);
            }
        } else {
            let old = fields::local(&mut dest, relative, &item.field, Some(&item.value), variant)?;
            if digest(&old)? != digest(&inherited)? {
                return Err(conflict(format!(
                    "an intermediate override masks {full}; apply to its owner first"
                )));
            }
        }
    }
    *applied = Some(path.clone());
    store(inputs, path, Some(hash), &dest)?;
    remove(doc, &root, &items)?;
    Ok(json!({"target":target,"to":to,"source_hash":hash,"fields":items.len()}))
}

// Count every placement, including inactive layers, while reading each distinct
// resource only once. Eight sample paths are enough even for a large hierarchy.
#[derive(Clone, Default)]
struct Impact {
    count: usize,
    examples: Vec<String>,
}
impl Impact {
    fn collect(
        inputs: &eval::Inputs,
        doc: &SceneDocument,
        base: &Path,
        needle: &Path,
        memo: &mut BTreeMap<PathBuf, Self>,
        depth: usize,
    ) -> Result<Self> {
        if depth >= 64 {
            return Err(error(
                DiagnosticCode::SceneReferenceCycle,
                "reference depth exceeded",
            ));
        }
        let mut out = Self::default();
        for (id, r) in &doc.references {
            let entry = if let Some(local) = &r.local {
                Self::collect(inputs, local, base, needle, memo, depth + 1)?
            } else {
                let res = resource(doc, &r.resource)?;
                let key = base.join(&res.uri);
                if let Some(v) = memo.get(&key) {
                    v.clone()
                } else {
                    let path = resolve(base, &res.uri);
                    let entry = if path == needle {
                        Self {
                            count: 1,
                            examples: vec![String::new()],
                        }
                    } else {
                        let data = bytes(inputs, &path)?;
                        let sub = parse(&data)?;
                        Self::collect(
                            inputs,
                            &sub,
                            path.parent().unwrap_or(base),
                            needle,
                            memo,
                            depth + 1,
                        )?
                    };
                    memo.insert(key, entry.clone());
                    entry
                }
            };
            out.count = out
                .count
                .checked_add(entry.count)
                .ok_or_else(|| invalid("too many placements"))?;
            for suffix in entry.examples.into_iter().take(8 - out.examples.len()) {
                out.examples.push(if suffix.is_empty() {
                    id.to_string()
                } else {
                    format!("{id}/{suffix}")
                })
            }
        }
        Ok(out)
    }
}

#[derive(Default)]
pub(crate) struct Changes {
    pub events: Vec<Value>,
    applied: BTreeMap<usize, PathBuf>,
}
impl Changes {
    // Count from the root, even for an apply inside a local group.
    pub fn finish(mut self, inputs: &eval::Inputs, root: &SceneDocument) -> Result<Vec<Value>> {
        let mut cache = BTreeMap::new();
        for (index, path) in self.applied {
            if !cache.contains_key(&path) {
                let count =
                    Impact::collect(inputs, root, &inputs.base, &path, &mut BTreeMap::new(), 0)?;
                cache.insert(path.clone(), count);
            }
            let summary = &cache[&path];
            self.events[index]["placements"] = json!(summary.count);
            self.events[index]["examples"] = json!(summary.examples);
        }
        Ok(self.events)
    }
}

pub(crate) fn apply(
    doc: &mut SceneDocument,
    req: &PatchRequest,
    op: &PatchOp,
    inputs: &mut eval::Inputs,
    events: &mut Changes,
) -> Result<()> {
    use PatchOp::*;
    let mut applied = None;
    let mut detail = match op {
        Override {
            target,
            field,
            value,
        } => {
            let (scope, path) = owner(doc, target)?;
            fields::record(inputs, scope, &inputs.base, path, field, value)?;
            json!({"target":target,"field":field})
        }
        RevertOverride { target, field } => {
            let (scope, path) = owner(doc, target)?;
            let (root, items) = select(scope, path, field)?;
            remove(scope, &root, &items)?;
            json!({"target":target,"fields":items.len()})
        }
        ApplyOverride {
            target,
            field,
            to,
            source_hash,
        } => {
            let (scope, path) = owner(doc, target)?;
            let prefix = &target[..target.len() - path.len()];
            let dest = to
                .strip_prefix(prefix)
                .ok_or_else(|| invalid("to must be a reference in the selected group"))?;
            let mut answer = promote(inputs, scope, path, field, dest, *source_hash, &mut applied)?;
            answer["target"] = json!(target);
            answer["to"] = json!(to);
            answer
        }
        Unpack { target } | UnpackAll { target } => {
            let (scope, path) = owner(doc, target)?;
            unpack(
                inputs,
                scope,
                &inputs.base,
                path,
                matches!(op, UnpackAll { .. }),
                0,
            )?;
            json!({"target":target,"local":true})
        }
        MakeUnique { target, name } | CreateVariant { target, name } => {
            let (scope, path) = owner(doc, target)?;
            let mut answer = fork(
                inputs,
                scope,
                path,
                name,
                matches!(op, CreateVariant { .. }),
            )?;
            answer["target"] = json!(target);
            answer
        }
        EditGroup { target, ops } => {
            let mut group = doc;
            for id in target.split('/') {
                group = reference_mut(group, id)?.local.as_mut().ok_or_else(|| {
                    invalid(format!("{id} is still linked; use override or unpack"))
                })?;
            }
            let sub = PatchRequest {
                ops: ops.clone(),
                scene_id: group.scene_id.clone(),
                validate: None,
                inspect: None,
                ..req.clone()
            };
            sub.validate_references(group)?;
            patch::apply(group, &sub, inputs, &mut cache::Cache::default(), events)?;
            json!({"target":target,"local":true})
        }
        _ => unreachable!(),
    };
    if let Some(path) = applied {
        events.applied.insert(events.events.len(), path);
    }
    detail["op"] = json!(match op {
        Override { .. } => "override",
        RevertOverride { .. } => "revert_override",
        ApplyOverride { .. } => "apply_override",
        MakeUnique { .. } => "make_unique",
        CreateVariant { .. } => "create_variant",
        Unpack { .. } => "unpack",
        UnpackAll { .. } => "unpack_all",
        EditGroup { .. } => "edit_group",
        _ => unreachable!(),
    });
    events.events.push(detail);
    Ok(())
}

impl Session {
    /// Return a bounded page of local differences, including conflicts. Does
    /// not require successful tessellation, so stale overrides can be diagnosed.
    pub fn list_overrides(
        &self,
        target: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        if !(1..=64).contains(&limit) {
            return Err(invalid("limit must be 1..64"));
        }
        let doc = self.document()?;
        let mut rows = Vec::new();
        let mut total = 0;
        if let Some(path) = target {
            reference(doc, split(path)?.0)?;
        }
        let mut todo = vec![(String::new(), doc)];
        while let Some((prefix, doc)) = todo.pop() {
            for (id, r) in &doc.references {
                if let Some(local) = &r.local {
                    todo.push((format!("{prefix}{id}/"), local));
                }
                for item in &r.overrides {
                    let path = format!("{prefix}{id}/{}", item.target);
                    if target.is_some_and(|t| !within(&path, t)) {
                        continue;
                    }
                    total += 1;
                    if total <= offset || rows.len() >= limit {
                        continue;
                    }
                    let mut row =
                        json!({"target":path,"field":item.field,"value":compact(&item.value)});
                    match source_field(
                        &self.inputs,
                        doc,
                        &self.inputs.base,
                        r,
                        &item.target,
                        &item.field,
                    ) {
                        Ok(v) => {
                            row["conflict"] = json!(item.base_hash != Some(digest(&v)?));
                            row["inherited"] = compact(&v);
                        }
                        Err(e) => {
                            row["conflict"] = json!(true);
                            row["error"] = json!(e.to_string());
                        }
                    }
                    rows.push(row);
                }
            }
        }
        Ok(
            json!({"revision":self.revision,"overrides":rows,"total":total,"offset":offset,"truncated":offset.saturating_add(rows.len())<total}),
        )
    }
}

fn compact(v: &Value) -> Value {
    let data = serde_json::to_vec(v).unwrap();
    if data.len() > 1024 {
        json!({"bytes":data.len(),"hash":ContentHash::from_bytes(&data)})
    } else {
        v.clone()
    }
}
