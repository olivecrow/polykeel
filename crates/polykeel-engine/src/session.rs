use super::*;
use polykeel_render::HeadlessRenderer;
/// Optional features common to file jobs and warm sessions.
pub const MODELING_FEATURES: &[&str] = &[
    "nested_prefabs",
    "indexed_mesh",
    "check_asset",
    "face_visibility",
    "visibility_sampling",
    "automatic_visibility",
    "inspect_asset",
    "loft_preserve_samples",
    "subdivide_selected",
    "curve_deform",
    "project_vertices",
    "grow_faces",
    "bridge_loops",
    "bisect",
    "legacy_snapshot",
    "height_stamp",
    "soft_move",
    "geodesic",
    "smooth_subdivision",
    "look_at",
    "asset_isolation",
    "penetration",
    "lod_deviation",
    "metadata",
    "transfer_surface",
    "cleanup",
    "loop_cut",
    "bend",
    "taper",
    "twist",
];

#[derive(Clone, Debug, Serialize)]
pub struct DescribeReport {
    pub version: &'static str,
    pub schema_version: u32,
    pub gpu_initialized: bool,
    pub capabilities: Vec<&'static str>,
    pub presets: Vec<CapturePreset>,
    pub modes: Vec<InspectMode>,
    pub styles: Vec<CaptureStyle>,
}
#[derive(Clone, Debug, Serialize)]
pub struct LoadResult {
    pub scene_id: String,
    pub revision: Revision,
    pub input_hash: ContentHash,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct SessionStatus {
    pub scene_id: Option<String>,
    pub revision: Revision,
    pub review_revision: ReviewRevision,
    pub gpu_initialized: bool,
    pub cached_nodes: usize,
    pub cached_parts: usize,
    pub checkpoints: Vec<String>,
    pub last_build: Option<EvalSummary>,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QueryRequest {
    pub kind: String,
    pub part: Option<PartId>,
    pub target: Option<String>,
    pub selector: Option<SelectorAst>,
    pub revision: Option<Revision>,
}
impl QueryRequest {
    pub fn new(kind: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            ..Default::default()
        }
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct PartInfo {
    pub id: String,
    pub node: NodeId,
    pub transform: Transform3,
    pub bounds: Aabb3,
    pub tags: Vec<String>,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    pub control_hash: ContentHash,
    pub snapshot_hash: ContentHash,
    pub vertices: usize,
    pub triangles: usize,
    pub supports: Vec<String>,
    pub supported_parts: Vec<String>,
    pub variant: Variant,
    pub detail_tier: DetailTier,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct QueryResult {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed: Option<IndexedInfo>,
    pub revision: Revision,
    pub review_revision: ReviewRevision,
    pub parts: Vec<PartInfo>,
    pub bounds: Option<Aabb3>,
    pub anchors: BTreeMap<String, BTreeMap<AnchorId, AnchorPose>>,
    pub selections: Vec<Selection>,
    pub reference_images: Vec<ReferenceImage>,
    pub stats: Option<EvalSummary>,
}
#[derive(Clone)]
pub(crate) struct Snapshot {
    pub doc: Arc<SceneDocument>,
    pub world: Arc<WorldAssembly>,
    pub revision: Revision,
    pub diagnostics: Vec<Diagnostic>,
}
#[derive(Default)]
pub struct Session {
    pub(crate) asset: Option<asset::Asset>,
    pub(crate) indexed: Option<indexed::IndexedPart>,
    pub(crate) doc: Option<Arc<SceneDocument>>,
    pub(crate) inputs: eval::Inputs,
    pub(crate) revision: Revision,
    pub(crate) review: Option<ReviewState>,
    pub(crate) ops: BTreeMap<String, (ContentHash, PatchResult)>,
    pub(crate) compact_ops: BTreeMap<String, ContentHash>,
    pub(crate) review_ops: BTreeMap<String, (ContentHash, ReviewPatchResult)>,
    pub(crate) cache: cache::Cache,
    pub(crate) world: Option<Arc<WorldAssembly>>,
    pub(crate) last: Option<EvalSummary>,
    pub(crate) previous: Option<Snapshot>,
    pub(crate) diagnostics: Vec<Diagnostic>,
    pub(crate) renderer: Option<HeadlessRenderer>,
    pub(crate) scene_frames: frames::Frames<(Revision, ReviewRevision, [u8; 32], usize)>,
}
impl Session {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn describe(&self) -> DescribeReport {
        use CapturePreset::*;
        use InspectMode::*;
        DescribeReport {
            version: env!("CARGO_PKG_VERSION"),
            schema_version: 1,
            gpu_initialized: self.renderer.is_some(),
            capabilities: MODELING_FEATURES
                .iter()
                .copied()
                .chain([
                    "build",
                    "query",
                    "sample_path",
                    "scatter_surface",
                    "patch",
                    "compact",
                    "review",
                    "check",
                    "inspect",
                    "load_preview",
                    "compile",
                    "checkpoint",
                    "uv_handoff",
                    "bake_handoff",
                ])
                .collect(),
            presets: vec![
                Quick384,
                Vision512,
                Detail768,
                Review1024,
                Showcase1080,
                Sheet4,
                Custom,
            ],
            modes: vec![
                Clay,
                MaterialPreview,
                Wireframe,
                ControlCage,
                FaceNormal,
                HardEdge,
                CreaseMask,
                PartId,
                ErrorOverlay,
                Depth,
                XRay,
            ],
            styles: vec![
                CaptureStyle::Wireframe,
                CaptureStyle::SimpleLit,
                CaptureStyle::TexturedLit,
                CaptureStyle::LitWire,
                CaptureStyle::TexturedWire,
            ],
        }
    }
    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            scene_id: self
                .doc
                .as_ref()
                .map(|d| d.scene_id.clone())
                .or_else(|| self.indexed.as_ref().map(|p| p.id.to_string()))
                .or_else(|| self.asset.as_ref().map(|_| "asset".into())),
            revision: self.revision,
            review_revision: self.review_revision(),
            gpu_initialized: self.renderer.is_some(),
            cached_nodes: self.cache.nodes.len(),
            cached_parts: self.cache.parts.len(),
            last_build: self.last.clone(),
            checkpoints: self
                .doc
                .iter()
                .flat_map(|d| d.nodes.values())
                .filter_map(|n| {
                    if let NodeOp::Checkpoint { checkpoint_id, .. } = n {
                        Some(checkpoint_id.clone())
                    } else {
                        None
                    }
                })
                .collect(),
        }
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    pub fn review_revision(&self) -> ReviewRevision {
        self.review
            .as_ref()
            .map(|r| r.review_revision)
            .unwrap_or_default()
    }
    pub fn review_state(&self) -> Option<&ReviewState> {
        self.review.as_ref()
    }
    pub fn document(&self) -> Result<&SceneDocument> {
        self.doc
            .as_deref()
            .ok_or_else(|| invalid("no scene loaded"))
    }
    pub fn world(&self) -> Result<&WorldAssembly> {
        self.world
            .as_deref()
            .ok_or_else(|| invalid("scene has not been built"))
    }
    pub fn base_dir(&self) -> &Path {
        &self.inputs.base
    }
    /// Provide a read-only virtual resource, with the same path resolution as a file.
    pub fn register_reference(&mut self, path: impl AsRef<Path>, source: impl AsRef<[u8]>) {
        let path = path.as_ref();
        self.inputs
            .files
            .insert(prefab::normalized(path), Arc::from(source.as_ref()));
    }
    pub fn load_path(
        &mut self,
        path: &Path,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<LoadResult> {
        let path = path.canonicalize().map_err(invalid)?;
        let doc = SceneDocument::parse_json(std::str::from_utf8(&read(&path)?).map_err(invalid)?)?;
        self.load_inline(
            doc,
            path.parent().map(Path::to_owned),
            replace,
            base_revision,
        )
    }
    pub(crate) fn check_replace(
        &self,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<()> {
        if ((self.doc.is_some() || self.indexed.is_some() || self.asset.is_some())
            && (!replace || base_revision != Some(self.revision)))
            || base_revision.is_some_and(|r| r != self.revision)
        {
            return Err(error(
                DiagnosticCode::RevisionConflict,
                "replace requires current base_revision",
            ));
        }
        Ok(())
    }

    pub fn load_inline(
        &mut self,
        doc: SceneDocument,
        base_dir: Option<PathBuf>,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<LoadResult> {
        doc.require_modeling_scope()?;
        self.load_document(doc, base_dir, replace, base_revision, false)
    }

    /// Compatibility reader. Only saved documents, never inline authoring.
    pub fn load_legacy_path(
        &mut self,
        path: &Path,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<LoadResult> {
        let path = path.canonicalize().map_err(invalid)?;
        let doc = SceneDocument::parse_json(std::str::from_utf8(&read(&path)?).map_err(invalid)?)?;
        self.load_document(
            doc,
            path.parent().map(Path::to_owned),
            replace,
            base_revision,
            true,
        )
    }
    fn load_document(
        &mut self,
        doc: SceneDocument,
        base_dir: Option<PathBuf>,
        replace: bool,
        base_revision: Option<Revision>,
        legacy_snapshot: bool,
    ) -> Result<LoadResult> {
        self.check_replace(replace, base_revision)?;
        doc.validate_references()?;
        let base = match base_dir {
            Some(b) => b.canonicalize().unwrap_or(b),
            None => std::env::current_dir().map_err(invalid)?,
        };
        let revision = Revision(self.revision.0 + 1);
        let result = LoadResult {
            scene_id: doc.scene_id.clone(),
            input_hash: doc.canonical_hash(),
            revision,
            warnings: if legacy_snapshot {
                vec!["Read-only legacy snapshot. Export to a fresh directory.".into()]
            } else {
                vec![]
            },
        };
        let files = std::mem::take(&mut self.inputs.files);
        self.replace_subject();
        self.inputs = eval::Inputs {
            legacy_snapshot,
            base,
            files,
            revision,
            ..Default::default()
        };
        self.review = Some(ReviewState {
            schema_version: 1,
            scene_id: doc.scene_id.clone(),
            review_revision: ReviewRevision(0),
            reference_images: vec![],
            cameras: None,
            extensions: Extensions::new(),
        });
        self.doc = Some(Arc::new(doc));
        self.revision = revision;
        Ok(result)
    }
    pub fn build(&mut self) -> Result<EvalSummary> {
        if let Some(p) = &self.indexed {
            return Ok(p.summary());
        }
        let mut cache = self.cache.clone();
        let (world, s) = self.inputs.build(self.document()?, &mut cache)?;
        self.cache = cache;
        self.world = Some(Arc::new(world));
        self.scene_frames = Default::default();
        self.last = Some(s.clone());
        Ok(s)
    }
    pub(crate) fn snapshot(&self) -> Result<Snapshot> {
        Ok(Snapshot {
            doc: self.doc.clone().ok_or_else(|| invalid("no scene"))?,
            world: self.world.clone().ok_or_else(|| invalid("no evaluation"))?,
            revision: self.revision,
            diagnostics: self.diagnostics.clone(),
        })
    }
    pub(crate) fn ensure(&mut self) -> Result<()> {
        if self.world.is_none() {
            self.build()?;
        }
        Ok(())
    }
    pub fn query(&mut self, req: QueryRequest) -> Result<QueryResult> {
        if req.revision.is_some_and(|r| r != self.revision) {
            return Err(error(DiagnosticCode::RevisionConflict, "stale query"));
        }
        if let Some(p) = &self.indexed {
            return p.query(req, self.revision);
        }
        self.document()?;
        let mut out = QueryResult {
            revision: self.revision,
            review_revision: self.review_revision(),
            ..Default::default()
        };
        if req.kind == "reference_images" {
            out.reference_images = self.review.as_ref().unwrap().reference_images.clone();
            return Ok(out);
        }
        self.ensure()?;
        let world = self.world()?;
        if req.kind == "stats" {
            out.stats = self.last.clone();
            return Ok(out);
        }
        if !matches!(
            req.kind.as_str(),
            "parts" | "bounds" | "anchors" | "selector" | "select" | "snapshot" | ""
        ) {
            return Err(invalid("unknown query kind"));
        }
        if let Some(ast) = &req.selector {
            out.selections = selector::select(world, ast)?;
            return Ok(out);
        }
        let target = req.target.or_else(|| req.part.map(|p| p.to_string()));
        if let Some(v) = &target
            && !world.parts.contains_key(v)
        {
            let s = SnapshotTarget::parse(v)?;
            let (path, p) = world.resolve(&s.part, s.instance.as_ref())?;
            let (domain, indices) = selector::indexed_snapshot(
                &p.selection_mesh,
                &p.evaluated.provenance,
                s.element
                    .as_ref()
                    .ok_or_else(|| invalid("missing snapshot element"))?,
            )?;
            out.selections.push(Selection {
                edge_stats: if domain == SelectorDomain::Edge {
                    EdgeSelectionStats::measure(&p.selection_mesh, &indices, DMat4::IDENTITY)?
                } else {
                    None
                },
                part: path,
                domain,
                indices,
                snapshot_hash: p.snapshot_hash,
            });
            return Ok(out);
        }
        for (path, p) in &world.parts {
            if target.as_ref().is_some_and(|v| v != path) {
                continue;
            }
            let q = world.placed(p);
            let b = q.world_aabb;
            out.bounds = Some(out.bounds.map_or(b, |a| a.union(b)));
            let mut anchors = BTreeMap::new();
            for (id, a) in &q.anchors {
                let (position, frame) = q.world_anchor(Some(id))?;
                anchors.insert(
                    id.clone(),
                    AnchorPose {
                        position,
                        frame: Some(frame),
                        axis: a
                            .axis
                            .map(|axis| q.matrix().transform_vector3(axis).normalize()),
                    },
                );
            }
            out.anchors.insert(path.clone(), anchors);
            let related = |map: &BTreeMap<AssemblyKey, BTreeSet<AssemblyKey>>| {
                map.get(&q.key)
                    .into_iter()
                    .flatten()
                    .map(qualified)
                    .collect()
            };
            out.parts.push(PartInfo {
                id: path.clone(),
                node: p.node.clone(),
                transform: q.transform,
                bounds: b,
                tags: q.tags.clone(),
                geometry_hash: p.geometry_hash,
                topology_hash: p.topology_hash,
                control_hash: p.control_hash,
                snapshot_hash: p.snapshot_hash,
                vertices: p.mesh.positions.len(),
                triangles: p.mesh.indices.len(),
                supports: related(&world.scene.relations.supports),
                supported_parts: related(&world.scene.relations.supported_parts),
                variant: p.variant,
                detail_tier: p.tier,
            });
        }
        Ok(out)
    }
    /// Explicit close frees the device. A new subject in the same session
    /// can reuse its pipelines, with no image or scene caches carried over.
    pub(crate) fn replace_subject(&mut self) {
        let renderer = self.renderer.take();
        self.close_scene();
        self.renderer = renderer;
    }
    pub fn close_scene(&mut self) {
        *self = Self::default();
    }
    pub fn shutdown(&mut self) {
        self.close_scene();
    }
}
impl WorldAssembly {
    pub(crate) fn resolve(
        &self,
        id: &PartId,
        instance: Option<&InstanceId>,
    ) -> Result<(String, &EvaluatedPart)> {
        let path = instance.map_or_else(|| id.to_string(), |i| format!("{id}/{i}"));
        let p = self.part(&path)?;
        if p.instance.as_ref() != instance {
            return Err(invalid("wrong instance"));
        }
        Ok((path, p))
    }
}
