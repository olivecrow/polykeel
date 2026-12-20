use super::*;
pub(super) fn relative(path: &Path, to: &Path) -> Result<String> {
    let mut prefix = PathBuf::new();
    for parent in to.ancestors() {
        if let Ok(suffix) = path.strip_prefix(parent) {
            return Ok(prefix.join(suffix).to_string_lossy().replace('\\', "/"));
        }
        prefix.push("..")
    }
    Ok(path.to_string_lossy().into_owned())
}

// Only changed files and the ancestors needed to reach them are written.
// All other links, including siblings of an unpacked group, stay live.
#[derive(Default)]
struct Bundle {
    names: BTreeMap<PathBuf, Option<String>>,
    active: BTreeSet<PathBuf>,
    files: BTreeMap<String, SceneDocument>,
}
impl Bundle {
    fn collect(
        &mut self,
        inputs: &eval::Inputs,
        doc: &mut SceneDocument,
        base: &Path,
        out: &Path,
        depth: usize,
    ) -> Result<bool> {
        if depth >= 64 {
            return Err(error(
                DiagnosticCode::SceneReferenceCycle,
                "bundle depth exceeded",
            ));
        }
        let mut changed = false;
        for r in doc.references.values_mut() {
            if let Some(local) = &mut r.local {
                changed |= self.collect(inputs, local, base, out, depth + 1)?;
            }
        }
        for res in doc
            .resources
            .values_mut()
            .filter(|r| r.kind == ResourceKind::Scene)
        {
            let path = resolve(base, &res.uri);
            if !self.names.contains_key(&path) {
                if !self.active.insert(path.clone()) {
                    return Err(error(DiagnosticCode::SceneReferenceCycle, path.display()));
                }
                let data = bytes(inputs, &path)?;
                checked_hash(&data, res)?;
                let mut sub = parse(&data)?;
                let dir = path.parent().unwrap_or(base);
                let dirty = self.collect(inputs, &mut sub, dir, out, depth + 1)?;
                let name = if dirty
                    || inputs.sources.contains_key(&path)
                    || inputs.files.contains_key(&path)
                {
                    // Names never come from a caller-controlled filesystem path.
                    let name = format!("source_{:04}.json", self.files.len() + 1);
                    relocate(&mut sub, dir, out)?;
                    self.files.insert(name.clone(), sub);
                    Some(name)
                } else {
                    None
                };
                self.names.insert(path.clone(), name);
                self.active.remove(&path);
            }
            if let Some(name) = &self.names[&path] {
                if res.hash.is_some() {
                    return Err(conflict("cannot rewrite a pinned scene dependency"));
                }
                res.uri = out.join(name).to_string_lossy().into_owned();
                changed = true;
            }
        }
        Ok(changed)
    }
}

fn verify_paths(
    doc: &SceneDocument,
    out: &Path,
    files: &BTreeMap<String, SceneDocument>,
) -> Result<()> {
    let resources = doc.resources.values().map(|res| &res.uri);
    let textures = doc
        .materials
        .values()
        .flat_map(|m| m.textures.values())
        .filter_map(|t| t.uri.as_ref());
    for uri in resources.chain(textures) {
        if !uri.starts_with("embedded:") && !files.contains_key(uri) && !out.join(uri).is_file() {
            return Err(invalid(format!("missing resource file {uri}")));
        }
    }
    for local in doc.references.values().filter_map(|r| r.local.as_ref()) {
        verify_paths(local, out, files)?;
    }
    Ok(())
}

impl Session {
    pub fn has_source_edits(&self) -> bool {
        !self.inputs.sources.is_empty()
    }

    /// Build and verify an isolated, reloadable revision. The caller owns the
    /// fresh staging directory. Never replace an input or follow an output link.
    pub fn write_scene_bundle(&self, dir: &Path) -> Result<Vec<String>> {
        use std::io::Write;
        if self.inputs.legacy_snapshot {
            return Err(invalid("legacy snapshot is read-only. Export GLB or OBJ"));
        }
        let out = dir.canonicalize().map_err(invalid)?;
        let mut doc = self.document()?.clone();
        let mut bundle = Bundle::default();
        if self.has_source_edits() || !self.inputs.files.is_empty() {
            self.inputs.guard_sources()?;
            bundle.collect(&self.inputs, &mut doc, &self.inputs.base, &out, 0)?;
        }
        relocate(&mut doc, &self.inputs.base, &out)?;
        bundle.files.insert("scene.json".into(), doc);
        for scene in bundle.files.values() {
            verify_paths(scene, &out, &bundle.files)?;
        }
        for (file, scene) in &bundle.files {
            let mut dest = fs::File::create_new(out.join(file)).map_err(invalid)?;
            let data = serde_json::to_vec_pretty(scene).map_err(invalid)?;
            dest.write_all(&data).map_err(invalid)?;
        }
        let mut check = Session::new();
        check.load_path(&out.join("scene.json"), false, None)?;
        check.build()?;
        self.inputs.guard_sources()?;
        Ok(bundle.files.into_keys().collect())
    }
}

impl eval::Inputs {
    pub(crate) fn guard_sources(&self) -> Result<()> {
        for (path, edit) in &self.sources {
            let ok = match (self.files.get(path), edit.original) {
                (Some(bytes), Some(expected)) => ContentHash::from_bytes(bytes) == expected,
                (None, Some(expected)) => {
                    fs::read(path).is_ok_and(|v| ContentHash::from_bytes(&v) == expected)
                }
                (None, None) => !path.exists(),
                _ => false,
            };
            if !ok {
                return Err(conflict(format!(
                    "source changed outside the session: {}",
                    path.display()
                )));
            }
        }
        Ok(())
    }
}
