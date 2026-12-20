use super::*;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BakeRequest {
    pub part: PartId,
    pub pair_id: String,
    pub cage_offset: Option<f64>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompileRequest {
    pub output_dir: PathBuf,
    pub base_name: String,
    pub preset: io::ExportPreset,
    pub format: ExportFormat,
    pub axis_conversion: AxisConversion,
    pub pivot: PivotSpec,
    pub pivot_anchor_pos: Option<DVec3>,
    pub embed_textures: bool,
    pub validate: Option<ValidateRequest>,
    pub uv_handoff: Vec<PartId>,
    pub bake_handoff: Vec<BakeRequest>,
}
impl Default for CompileRequest {
    fn default() -> Self {
        Self {
            output_dir: ".".into(),
            base_name: String::new(),
            preset: io::ExportPreset::Gltf,
            format: ExportFormat::Glb,
            axis_conversion: AxisConversion::Standard,
            pivot: PivotSpec::Named(Pivot::Preserve),
            pivot_anchor_pos: None,
            embed_textures: true,
            validate: Some(ValidateRequest::default()),
            uv_handoff: vec![],
            bake_handoff: vec![],
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct CompileResult {
    pub job_id: String,
    pub revision: Revision,
    pub geometry_path: PathBuf,
    pub meta_path: PathBuf,
    pub report_path: PathBuf,
    pub build_path: PathBuf,
    pub mtl_path: Option<PathBuf>,
    pub manifest: BuildManifest,
    pub losses: Vec<String>,
    pub uv_handoff: Vec<UvHandoffExport>,
    pub bake_handoff: Option<BakeHandoff>,
}
fn export_id(p: &AssemblyKey) -> Result<PartId> {
    PartId::new(qualified(p).replace('/', "."))
}
fn export(world: &WorldAssembly, p: &EvaluatedPart) -> Result<io::ExportMeshPart> {
    let q = &p.placed;
    let links = |map: &BTreeMap<AssemblyKey, BTreeSet<AssemblyKey>>| {
        map.get(&q.key)
            .into_iter()
            .flatten()
            .map(export_id)
            .collect::<Result<Vec<_>>>()
    };
    let id = export_id(&q.key)?;
    let prepare = |mut material: MaterialDef| {
        material.preview_projection = None;
        material.preview_tile_size = None;
        for t in material.textures.values_mut() {
            let derived = format!("{}.transformed", t.uv_channel.as_deref().unwrap_or("uv0"));
            if p.mesh.corner_uvs.contains_key(&derived) {
                t.uv_channel = Some(derived);
            }
        }
        material
    };
    let material = prepare(p.material.clone());
    let mesh = (*p.mesh).clone();
    let mut materials = BTreeMap::new();
    for slot in mesh.face_materials.iter().collect::<BTreeSet<_>>() {
        let def = p
            .materials
            .get(slot)
            .cloned()
            .map(prepare)
            .unwrap_or_else(|| material.clone());
        materials.insert(slot.clone(), def);
    }
    Ok(io::ExportMeshPart {
        part_id: id.clone(),
        node_id: p.node.clone(),
        name: id.to_string(),
        mesh,
        transform: q.transform,
        material_name: q.material_slot.to_string(),
        material,
        materials,
        tags: q.tags.clone(),
        anchors: q
            .anchors
            .iter()
            .map(|(k, a)| {
                (
                    k.clone(),
                    AnchorPose {
                        position: a.position,
                        axis: a.axis,
                        frame: a.frame,
                    },
                )
            })
            .collect(),
        supports: links(&world.scene.relations.supports)?,
        supported_parts: links(&world.scene.relations.supported_parts)?,
        detail_tier: p.tier,
        variant: p.variant,
        geometry_hash: p.geometry_hash,
        topology_hash: p.topology_hash,
        uv_binding_status: p.uv_status,
        authored_uv_channels: p
            .mesh
            .corner_uvs
            .keys()
            .filter(|k| !p.evaluated.external_uvs.contains_key(*k))
            .cloned()
            .collect(),
        lod_suffix: None,
    })
}
#[derive(Default)]
struct PreparedExport {
    parts: Vec<io::ExportMeshPart>,
    cameras: Vec<CameraMeta>,
    report: CheckReport,
    skipped_checks: Vec<(String, String)>,
    uv_handoff: Vec<UvHandoffExport>,
    bake_handoff: Option<BakeHandoff>,
    losses: Vec<String>,
}
fn wire_loss(part: &str, n: usize) -> Option<String> {
    (n != 0).then(|| format!("{part} omitted {n} loose edges from surface export"))
}
impl Session {
    fn compile_indexed(
        &self,
        req: CompileRequest,
        p: &indexed::IndexedPart,
    ) -> Result<CompileResult> {
        if req.validate.as_ref().is_some_and(|v| v.checks.is_some())
            || !req.uv_handoff.is_empty()
            || !req.bake_handoff.is_empty()
        {
            return Err(invalid(
                "named checks and handoffs require a scene document",
            ));
        }
        let (mesh, edges) = k::indexed_geometry(&p.mesh)?;
        let part = io::ExportMeshPart {
            part_id: p.id.clone(),
            node_id: p.node.clone(),
            name: p.id.to_string(),
            geometry_hash: mesh.geometry_hash()?,
            topology_hash: mesh.topology_hash(),
            mesh,
            transform: Transform3::default(),
            material_name: "default".to_owned(),
            material: MaterialDef::default(),
            materials: BTreeMap::new(),
            tags: vec![],
            anchors: BTreeMap::new(),
            supports: vec![],
            supported_parts: vec![],
            detail_tier: DetailTier::Detailed,
            variant: Variant::Default,
            uv_binding_status: UvBindingStatus::None,
            authored_uv_channels: vec![],
            lod_suffix: None,
        };
        self.publish(
            req,
            p.id.to_string(),
            p.snapshot,
            PreparedExport {
                parts: vec![part],
                losses: wire_loss(p.id.as_str(), edges.len()).into_iter().collect(),
                ..Default::default()
            },
        )
    }
    pub fn compile(&mut self, req: CompileRequest) -> Result<CompileResult> {
        if let Some(p) = &self.indexed {
            return self.compile_indexed(req, p);
        }
        self.build()?;
        let doc = self.document()?;
        let world = self.world()?;
        if world.preview_only {
            return Err(invalid("preview checkpoint cannot be exported as final"));
        }
        let report = if let Some(v) = &req.validate {
            let report = check::run(doc, world, self.revision, v, &self.inputs, &self.cache)?;
            if let Some(d) = report
                .diagnostics
                .iter()
                .find(|d| v.reject_on.contains(&d.severity))
            {
                return Err(error(d.code, "compile validation rejected"));
            }
            report
        } else {
            CheckReport::default()
        };
        let parts = world
            .parts
            .values()
            .map(|p| export(world, p))
            .collect::<Result<Vec<_>>>()?;
        let cameras = doc
            .cameras
            .iter()
            .map(|(id, c)| CameraMeta {
                camera_id: id.clone(),
                projection: c.projection,
                position: c.position,
                target: c.target,
                up: c.up,
                fov_deg: c.fov_deg,
                ortho_height: c.ortho_height,
                extensions: c.extensions.clone(),
            })
            .collect();
        let mut pairs = vec![];
        for pair in &req.bake_handoff {
            let variant = |v| {
                export(
                    world,
                    &check::variant(doc, &self.inputs, &self.cache, &pair.part, v)?,
                )
            };
            let high = variant(Variant::High)?;
            let low = variant(Variant::Low)?;
            let cage = pair
                .cage_offset
                .map(|d| k::make_projection_cage(&low.mesh, d))
                .transpose()?;
            pairs.push((&pair.pair_id, high, low, cage));
        }
        let mut uv_handoff = vec![];
        for id in &req.uv_handoff {
            let p = parts
                .iter()
                .find(|p| p.part_id == *id)
                .ok_or_else(|| invalid("invalid UV handoff target"))?;
            uv_handoff.push(io::export_uv_handoff(
                p,
                &p.mesh,
                &req.output_dir.join("uv").join(id.as_str()),
            )?);
        }
        let bake_handoff = if pairs.is_empty() {
            None
        } else {
            let refs = pairs
                .iter()
                .map(|(id, high, low, cage)| io::BakePairInput {
                    pair_id: id,
                    high,
                    low,
                    cage: cage.as_ref(),
                })
                .collect::<Vec<_>>();
            Some(io::export_bake_handoff(
                &refs,
                &req.output_dir.join("bake"),
            )?)
        };
        let skipped_checks = doc
            .checks
            .keys()
            .filter(|id| !report.checks_run.contains(id))
            .map(|id| (id.clone(), "outside requested validation".into()))
            .collect();
        let losses = world
            .parts
            .iter()
            .filter_map(|(id, p)| wire_loss(id, p.evaluated.loose_edges.len()))
            .collect();
        self.publish(
            req,
            doc.scene_id.clone(),
            doc.canonical_hash(),
            PreparedExport {
                parts,
                cameras,
                report,
                skipped_checks,
                uv_handoff,
                bake_handoff,
                losses,
            },
        )
    }
    fn publish(
        &self,
        req: CompileRequest,
        scene_id: String,
        input_hash: ContentHash,
        data: PreparedExport,
    ) -> Result<CompileResult> {
        let PreparedExport {
            parts,
            cameras,
            report,
            skipped_checks,
            uv_handoff,
            bake_handoff,
            losses,
        } = data;
        let output = io::compile_with_losses(
            &io::ExportRequest {
                scene_id: scene_id.clone(),
                revision: self.revision,
                input_hash,
                preset: req.preset,
                format: req.format,
                axis_conversion: req.axis_conversion,
                pivot: req.pivot,
                pivot_anchor_pos: req.pivot_anchor_pos,
                embed_textures: req.embed_textures,
                output_dir: req.output_dir,
                base_name: if req.base_name.is_empty() {
                    scene_id
                } else {
                    req.base_name
                },
                parts,
                diagnostics: report.diagnostics,
                checks_run: report.checks_run,
                skipped_checks,
                cameras,
            },
            losses,
        )?;
        Ok(CompileResult {
            job_id: output.job_id,
            revision: self.revision,
            geometry_path: output.geometry_path,
            meta_path: output.meta_path,
            report_path: output.report_path,
            build_path: output.build_path,
            mtl_path: output.mtl_path,
            manifest: output.manifest,
            losses: output.losses,
            uv_handoff,
            bake_handoff,
        })
    }
}
