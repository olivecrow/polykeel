use crate::{
    ExportBundleResult, ExportPreset, ExportRequest, Result, export_glb, export_obj, import_gltf,
    import_obj, invalid,
    obj_io::{basis, obj_uv},
    read,
    types::coordinates,
    write,
};
use polykeel_core::*;
use polykeel_ir::*;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

/// Only this run owns the staging directory. The old manifest always addresses
/// immutable files, including during the final same-volume rename.
pub(crate) struct Stage {
    pub id: String,
    pub dir: PathBuf,
    committed: bool,
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

impl Stage {
    pub fn new(root: &Path) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(invalid)?
            .as_nanos();
        let id = format!(
            "pk-{}-{time}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        fs::create_dir_all(root).map_err(invalid)?;
        let dir = root.join(format!(".{id}.tmp"));
        fs::create_dir(&dir).map_err(invalid)?;
        Ok(Self {
            id,
            dir,
            committed: false,
        })
    }

    pub fn relative(&self, file: &str) -> String {
        format!("{}/{file}", self.id)
    }

    pub fn outputs(&self) -> Result<Vec<BuildOutput>> {
        let mut files = fs::read_dir(&self.dir)
            .map_err(invalid)?
            .map(|f| f.map(|f| f.path()))
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(invalid)?;
        files.sort();
        files
            .iter()
            .map(|file| {
                let name = file
                    .file_name()
                    .and_then(|n| n.to_str())
                    .ok_or_else(|| invalid("invalid output name"))?;
                let kind = if name.ends_with(".meta.json") {
                    "meta"
                } else if name.ends_with(".report.json") {
                    "report"
                } else if name.ends_with(".json") {
                    "corner_map"
                } else if name.ends_with(".png")
                    || name.ends_with(".jpg")
                    || name.ends_with(".jpeg")
                {
                    "texture"
                } else {
                    file.extension().and_then(|v| v.to_str()).unwrap_or("mesh")
                };
                let bytes = read(file)?;
                if bytes.is_empty() {
                    return Err(invalid("empty output file"));
                }
                Ok(BuildOutput::Blake3 {
                    path: self.relative(name),
                    kind: kind.into(),
                    bytes: bytes.len() as u64,
                    blake3: ContentHash::from_bytes(&bytes).to_string()[7..].into(),
                })
            })
            .collect()
    }

    pub fn commit<T: Serialize + DeserializeOwned>(
        mut self,
        manifest: &T,
        path: &Path,
    ) -> Result<()> {
        static COMMIT: Mutex<()> = Mutex::new(());
        checked_json(&self.dir.join(".manifest.tmp"), manifest)?;
        let version = self.dir.with_file_name(&self.id);
        let _guard = COMMIT.lock().map_err(invalid)?;
        fs::rename(&self.dir, &version).map_err(invalid)?;
        self.dir = version;
        fs::rename(self.dir.join(".manifest.tmp"), path).map_err(invalid)?;
        self.committed = true;
        Ok(())
    }
}

fn checked_json<T: Serialize + DeserializeOwned>(path: &Path, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(invalid)?;
    write(path, &bytes)?;
    let actual = read(path)?;
    if actual != bytes {
        return Err(invalid("JSON readback mismatch"));
    }
    serde_json::from_slice::<T>(&actual).map_err(invalid)?;
    Ok(())
}

fn report(req: &ExportRequest, losses: &[String]) -> Result<Value> {
    let mut checks = BTreeSet::new();
    for id in req
        .checks_run
        .iter()
        .chain(req.skipped_checks.iter().map(|(id, _)| id))
    {
        if !checks.insert(NodeId::new(id)?) {
            return Err(invalid("duplicate or contradictory check"));
        }
    }
    if req
        .skipped_checks
        .iter()
        .any(|(_, reason)| reason.is_empty())
        || req.diagnostics.iter().any(|d| {
            d.revision != req.revision
                || !(0.0..=1.0).contains(&d.confidence)
                || d.method.is_empty()
        })
    {
        return Err(invalid("invalid diagnostic report or revision"));
    }
    let skipped: BTreeMap<_, _> = req.skipped_checks.iter().map(|(k, v)| (k, v)).collect();
    Ok(
        json!({"schema_version":1,"scene_id":req.scene_id,"revision":req.revision,
        "diagnostics":req.diagnostics,"checks_run":req.checks_run,"skipped_checks":skipped,
        "extensions":{"losses":losses}}),
    )
}

fn metadata(req: &ExportRequest, geometry: &str) -> Result<AssetMeta> {
    let preset = serde_json::to_value(req.preset)
        .map_err(invalid)?
        .as_str()
        .unwrap()
        .to_owned();
    let pivot_anchor = if matches!(req.pivot, PivotSpec::Named(Pivot::Anchor)) {
        let mut matches = req
            .parts
            .iter()
            .flat_map(|p| &p.anchors)
            .filter(|(_, a)| Some(a.position) == req.pivot_anchor_pos);
        let (id, _) = matches
            .next()
            .ok_or_else(|| invalid("unknown pivot anchor"))?;
        if matches.next().is_some() {
            return Err(invalid("ambiguous pivot anchor"));
        }
        Some(id.clone())
    } else {
        None
    };
    let mut coords = coordinates();
    let conversion = basis(req);
    if req.axis_conversion == AxisConversion::Exporter {
        match req.preset {
            ExportPreset::Unity => coords.handedness = Handedness::Lh,
            ExportPreset::Unreal => {
                coords = Coordinates {
                    handedness: Handedness::Lh,
                    up: Axis::PosZ,
                    forward: Axis::PosX,
                    unit: Unit::Cm,
                }
            }
            _ => {}
        }
    }
    let direction = |d| conversion.transform_vector3(d).normalize();
    let mut cameras = req.cameras.clone();
    for camera in &mut cameras {
        camera.position = conversion.transform_point3(camera.position);
        camera.target = conversion.transform_point3(camera.target);
        camera.up = camera.up.map(direction);
        camera.ortho_height = camera.ortho_height.map(|h| h * conversion.x_axis.length());
    }
    let mut parts = Vec::new();
    for part in &req.parts {
        for (ids, forward) in [(&part.supports, true), (&part.supported_parts, false)] {
            for id in ids {
                if id == &part.part_id
                    || !req.parts.iter().any(|p| {
                        &p.part_id == id
                            && (if forward {
                                &p.supported_parts
                            } else {
                                &p.supports
                            })
                            .contains(&part.part_id)
                    })
                {
                    return Err(invalid(format!(
                        "{}: inconsistent support {id}",
                        part.part_id
                    )));
                }
            }
        }
        let mut anchors = part.anchors.clone();
        for pose in anchors.values_mut() {
            pose.position = conversion.transform_point3(pose.position);
            pose.axis = pose.axis.map(direction);
            if conversion != DMat4::IDENTITY {
                pose.frame = pose.frame.map(|q| {
                    DQuat::from_mat4(&(conversion * DMat4::from_quat(q) * conversion.inverse()))
                });
            }
        }
        let mut channels = part.channels(&part.mesh);
        if req.format == ExportFormat::Obj {
            channels = obj_uv(part, &channels)?.0.into_iter().collect();
        }
        let pivot = part.pivot(req)?;
        parts.push(PartMeta {
            part_id: part.part_id.clone(),
            node_id: part.node_id.clone(),
            zone_id: None,
            building_id: None,
            tags: part.tags.clone(),
            supports: part.supports.clone(),
            supported_parts: part.supported_parts.clone(),
            anchors,
            cameras: cameras.iter().map(|c| c.camera_id.clone()).collect(),
            mesh_refs: vec![format!("{geometry}#{}", part.output_name())],
            material_slots: part.slots(&part.mesh)?,
            detail_tier: part.detail_tier,
            variant: part.variant,
            geometry_hash: part.geometry_hash,
            topology_hash: part.topology_hash,
            corner_count: part.mesh.indices.len() as u64 * 3,
            uv_binding_status: part.uv_binding_status,
            bake_pair_refs: None,
            authored_uv_channels: Some(part.authored_uv_channels.clone()),
            checkpoint_source: None,
            texture_bindings: (!part.material.textures.is_empty())
                .then(|| part.material.textures.clone()),
            extensions: BTreeMap::from([
                ("uv_channels".into(), json!(channels)),
                ("transform".into(), json!(part.transform)),
                ("pivot_offset".into(), json!(pivot)),
            ]),
        });
    }
    Ok(AssetMeta {
        schema_version: 1,
        asset_id: req.scene_id.clone(),
        input_hash: req.input_hash,
        coordinates: coords,
        parts,
        cameras,
        export_profile: ExportProfile {
            import_profile: format!(
                "{preset}-{}",
                if req.format == ExportFormat::Obj {
                    "obj"
                } else {
                    "glb"
                }
            ),
            preset,
            format: req.format,
            axis_conversion: req.axis_conversion,
            pivot: req.pivot.clone(),
            pivot_anchor,
        },
        extensions: Extensions::new(),
    })
}

pub fn compile_and_publish(req: &ExportRequest) -> Result<ExportBundleResult> {
    compile_with_losses(req, vec![])
}

/// Carry control-net losses through to both the report and the caller.
pub fn compile_with_losses(
    req: &ExportRequest,
    mut losses: Vec<String>,
) -> Result<ExportBundleResult> {
    let ext = match req.format {
        ExportFormat::Obj => "obj",
        ExportFormat::Glb if req.axis_conversion != AxisConversion::Exporter => "glb",
        _ => return Err(invalid("expected OBJ or a standard-axis GLB")),
    };
    let base = &req.base_name;
    if base.is_empty()
        || base.contains(['/', '\\', ':', '#', '\n', '\r'])
        || base == "."
        || base == ".."
    {
        return Err(invalid("expected a single base filename"));
    }
    let stage = Stage::new(&req.output_dir)?;
    let job_id = stage.id.clone();
    let target = req.output_dir.join(&job_id);
    let geometry = format!("{base}.{ext}");
    let meta = format!("{base}.meta.json");
    let report_name = format!("{base}.report.json");
    let build_path = req.output_dir.join(format!("{base}.build.json"));
    let path = stage.dir.join(&geometry);
    let (format_losses, vertices, triangles, mtl_path) = if req.format == ExportFormat::Glb {
        let stats = export_glb(&req.parts, req, &path)?;
        (stats.losses, stats.vertex_count, stats.triangle_count, None)
    } else {
        let stats = export_obj(&req.parts, req, &path)?;
        (
            stats.losses,
            stats.vertex_count,
            stats.triangle_count,
            Some(target.join(format!("{base}.mtl"))),
        )
    };
    losses.extend(format_losses);
    checked_json(&stage.dir.join(&meta), &metadata(req, &geometry)?)?;
    checked_json(&stage.dir.join(&report_name), &report(req, &losses)?)?;
    let outputs = stage.outputs()?;
    let imported = if req.format == ExportFormat::Glb {
        import_gltf(&path, None)?
    } else {
        import_obj(&path)?
    };
    if imported.mesh.positions.len() != vertices
        || imported.triangle_count != triangles
        || (req.format == ExportFormat::Obj
            && imported.material_slots.len() != imported.materials.len())
        || outputs != stage.outputs()?
    {
        return Err(invalid("export readback mismatch"));
    }
    let manifest = BuildManifest {
        schema_version: 1,
        job_id: job_id.clone(),
        input_hash: req.input_hash,
        status: BuildStatus::Completed,
        polykeel_version: env!("CARGO_PKG_VERSION").into(),
        kernel_backends: BTreeMap::new(),
        outputs,
        extensions: Extensions::new(),
    };
    stage.commit(&manifest, &build_path)?;
    Ok(ExportBundleResult {
        job_id,
        geometry_path: target.join(geometry),
        mtl_path,
        meta_path: target.join(meta),
        report_path: target.join(report_name),
        build_path,
        losses,
        manifest,
    })
}
