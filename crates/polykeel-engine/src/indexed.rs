//! Single indexed control net for interactive editing without a full scene
//! build after each command. Uses the same typed direct operations and guards.
use super::*;
use polykeel_mesh::{EditableMesh, ProvenanceTable, QueryIndex};
use rayon::prelude::*;
#[cfg(test)]
mod bench;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct IndexedInput {
    pub part: PartId,
    pub positions: PathBuf,
    pub triangles: PathBuf,
    pub edges: Option<PathBuf>,
    #[serde(default)]
    pub prepare: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexedInfo {
    pub part: PartId,
    pub vertices: usize,
    pub faces: usize,
    pub triangles: usize,
    pub loose_edges: usize,
    pub next_vertex: u32,
    pub next_face: u32,
    pub changed_vertices: usize,
    pub changed_faces: usize,
    pub snapshot_hash: ContentHash,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<Value>,
}

#[derive(Clone)]
pub(crate) struct IndexedPart {
    pub id: PartId,
    pub node: NodeId,
    pub mesh: EditableMesh<'static>,
    pub provenance: ProvenanceTable,
    pub snapshot: ContentHash,
    modifiers: BTreeSet<ModifierId>,
}

impl IndexedPart {
    pub fn summary(&self) -> EvalSummary {
        EvalSummary {
            total_vertices: self.mesh.vertex_count(),
            total_triangles: self.mesh.triangle_count(),
            ..Default::default()
        }
    }
    fn info(&self) -> IndexedInfo {
        let (changed_vertices, changed_faces) = self.mesh.changed_records();
        IndexedInfo {
            part: self.id.clone(),
            vertices: self.mesh.vertex_count(),
            faces: self.mesh.face_count(),
            triangles: self.mesh.triangle_count(),
            next_vertex: self.mesh.next_vertex(),
            next_face: self.mesh.next_face(),
            loose_edges: self.mesh.loose_edges().len(),
            changed_vertices,
            changed_faces,
            snapshot_hash: self.snapshot,
            element: None,
        }
    }
    pub fn query(&self, req: QueryRequest, revision: Revision) -> Result<QueryResult> {
        if req.part.as_ref().is_some_and(|p| p != &self.id) {
            return Err(invalid("unknown indexed part"));
        }
        if !matches!(
            req.kind.as_str(),
            "stats" | "select" | "selector" | "snapshot" | "mesh" | "parts" | ""
        ) {
            return Err(invalid("unknown indexed mesh query"));
        }
        let mut info = self.info();
        let mut out = QueryResult {
            revision,
            ..Default::default()
        };
        let (domain, indices) = if let Some(ast) = &req.selector {
            let ctx = selector::MeshContext {
                part: &self.id,
                node: &self.node,
                tags: &[],
                m: &self.mesh,
                provenance: &self.provenance,
            };
            (ast.domain, ctx.local(ast, Transform3::default())?)
        } else if let Some(s) = req.target.filter(|s| s != self.id.as_str()) {
            let t = SnapshotTarget::parse(&s)?;
            if t.part != self.id || t.instance.is_some() {
                return Err(invalid("unknown indexed part"));
            }
            let e = t
                .element
                .ok_or_else(|| invalid("missing snapshot element"))?;
            let resolved = selector::indexed_snapshot(&self.mesh, &self.provenance, &e)?;
            info.element = match e {
                SnapshotElement::Vertex(i) => Some(
                    json!({"position": self.mesh.point(i), "faces":self.mesh.incident_faces(i)}),
                ),
                SnapshotElement::Edge(i) => self
                    .mesh
                    .edge_at(i)
                    .map(|e| json!({"vertices":e,"faces":self.mesh.edge_faces(e)})),
                SnapshotElement::Face(i) => Some(json!({"vertices":self.mesh.face_vertices(i)})),
                _ => None,
            };
            resolved
        } else {
            out.stats = Some(self.summary());
            out.indexed = Some(info);
            return Ok(out);
        };
        out.indexed = Some(info);
        if !indices.is_empty() {
            out.selections.push(Selection {
                part: self.id.to_string(),
                domain,
                snapshot_hash: self.snapshot,
                edge_stats: if domain == SelectorDomain::Edge {
                    EdgeSelectionStats::measure(&self.mesh, &indices, DMat4::IDENTITY)?
                } else {
                    None
                },
                indices,
            });
        }
        Ok(out)
    }
}

impl Session {
    pub fn load_indexed(
        &mut self,
        input: IndexedInput,
        replace: bool,
        base_revision: Option<Revision>,
    ) -> Result<LoadResult> {
        self.check_replace(replace, base_revision)?;
        let source = Arc::new(io::read_indexed_mesh(&input.positions, &input.triangles)?);
        let mut mesh = EditableMesh::from_triangles(source.clone())?;
        if let Some(path) = input.edges {
            for edge in io::read_indexed_edges(&path)? {
                mesh.add_edge(edge)?;
            }
        }
        let geometry = if input.prepare && source.indices.len() >= 131_072 {
            rayon::join(
                || source.geometry_hash(),
                || {
                    QueryIndex::ALL
                        .into_par_iter()
                        .for_each(|index| mesh.prepare_index(index));
                },
            )
            .0?
        } else {
            if input.prepare {
                mesh.prepare_queries();
            }
            source.geometry_hash()?
        };
        let hash = super::element_hash(geometry, mesh.loose_edges().iter())?;
        let id = input.part;
        let mut provenance = ProvenanceTable::default();
        let mut record = nodes::record("indexed_mesh", vec![])?;
        record.owner = id.clone();
        provenance.intern(record)?;
        let revision = Revision(self.revision.0 + 1);
        let part = IndexedPart {
            node: NodeId::new(format!("{id}.geometry"))?,
            id: id.clone(),
            mesh,
            provenance,
            snapshot: hash,
            modifiers: BTreeSet::new(),
        };
        self.close_scene();
        self.revision = revision;
        self.last = Some(part.summary());
        self.indexed = Some(part);
        Ok(LoadResult {
            scene_id: id.to_string(),
            revision,
            input_hash: hash,
            warnings: vec![],
        })
    }
    pub fn save_indexed(&self, out: &Path) -> Result<io::IndexedFiles> {
        let p = self
            .indexed
            .as_ref()
            .ok_or_else(|| invalid("buffer export requires load(mesh=...)"))?;
        let (mesh, edges) = k::indexed_geometry(&p.mesh)?;
        io::publish_indexed_mesh(out, &mesh, &edges)
    }
    pub fn is_indexed(&self) -> bool {
        self.indexed.is_some()
    }
    pub fn preview_indexed(&self, req: &PatchRequest) -> Result<PatchResult> {
        let mut scratch = Session {
            indexed: self.indexed.clone(),
            revision: self.revision,
            ..Default::default()
        };
        let mut req = req.clone();
        req.inspect = None;
        scratch.patch(req, None)
    }
    pub(crate) fn patch_indexed(
        &mut self,
        req: &PatchRequest,
        hash: ContentHash,
    ) -> Result<PatchResult> {
        req.validate_syntax()?;
        let p = self
            .indexed
            .as_mut()
            .ok_or_else(|| invalid("no indexed mesh"))?;
        if req.scene_id != p.id.as_str() || req.validate.is_some() {
            return Err(invalid(
                "indexed edits require the loaded part and no scene checks",
            ));
        }
        // A single non-tag command already has a kernel transaction or a
        // fully preflighted write. Only multi-command or tag updates need
        // a separate copy-on-write root to roll back earlier mutations.
        let mut staged = None;
        let new_snapshot = digest(&(p.snapshot, hash))?;
        let mut ids = BTreeSet::new();
        let mut count = 0;
        let ctx = direct::Direct {
            part: &p.id,
            node: &p.node,
            tags: &[],
            material: None,
            transform: Transform3::default(),
            revision: self.revision,
            snapshot: Some(p.snapshot),
        };
        p.provenance.transaction(|table| {
            for op in &req.ops {
                let PatchOp::InsertModifier {
                    part,
                    modifier,
                    index: None,
                    before: None,
                    after: None,
                    ..
                } = op
                else {
                    return Err(invalid(
                        "indexed meshes accept append-only mesh_edit operations",
                    ));
                };
                let id = modifier.id();
                if *part != p.id || p.modifiers.contains(id) || !ids.insert(id.clone()) {
                    return Err(invalid("unknown indexed part or duplicate modifier"));
                }
                if let ModifierDef::SoftMove {
                    target,
                    enabled,
                    selector: None,
                    mask: None,
                    binding: None,
                    preserve: None,
                    translation,
                    rotation_xyzw,
                    scale,
                    pivot,
                    radius,
                    falloff,
                    curve,
                    distance_metric,
                    strength,
                    ..
                } = modifier.as_ref()
                {
                    if *enabled {
                        if count != 0 && matches!(target.as_ref(), EditTarget::Element(_)) {
                            return Err(error(
                                DiagnosticCode::RevisionConflict,
                                "element reference follows another edit",
                            ));
                        }
                        let mesh = staged.get_or_insert_with(|| p.mesh.clone());
                        let (domain, ids) = ctx.resolve(mesh, table, target)?;
                        let seeds = selector::indexed_vertices(mesh, domain, &ids)?;
                        if seeds.is_empty() {
                            return Err(invalid("no soft_move seeds"));
                        }
                        let center = pivot.unwrap_or_else(|| {
                            seeds.iter().map(|&i| mesh.point(i).unwrap()).sum::<DVec3>()
                                / seeds.len() as f64
                        });
                        k::soft_move_indexed(
                            mesh,
                            &seeds,
                            translation.unwrap_or_default(),
                            rotation_xyzw.unwrap_or(DQuat::IDENTITY),
                            scale.unwrap_or(DVec3::ONE),
                            center,
                            &k::SpatialFalloffMask {
                                shape: k::MaskShape::Sphere {
                                    center,
                                    radius: *radius,
                                },
                                falloff: *falloff,
                                curve: modifiers::fall_curve(*curve),
                                distance: if *distance_metric == DistanceMetric::Euclidean {
                                    k::DistanceMode::Euclidean
                                } else {
                                    k::DistanceMode::Connected
                                },
                                invert: false,
                                strength: strength.unwrap_or(1.),
                                preserve: Default::default(),
                            },
                        )?;
                        count += 1;
                    }
                    continue;
                }
                let ModifierDef::MeshEdit {
                    enabled,
                    edits,
                    selector: None,
                    mask: None,
                    binding: None,
                    preserve: None,
                    strength: None,
                    ..
                } = modifier.as_ref()
                else {
                    return Err(invalid(
                        "indexed meshes require mesh_edit or soft_move with per-edit targets",
                    ));
                };
                if *enabled {
                    let single = req.ops.len() == 1
                        && matches!(&edits[..], [edit] if !matches!(edit, MeshEdit::Tag { .. }));
                    let mesh = if single {
                        &mut p.mesh
                    } else {
                        staged.get_or_insert_with(|| p.mesh.clone())
                    };
                    for edit in edits {
                        if count != 0 && matches!(edit.target(), Some(EditTarget::Element(_))) {
                            return Err(error(
                                DiagnosticCode::RevisionConflict,
                                "element reference follows another edit",
                            ));
                        }
                        ctx.apply(mesh, table, edit)?;
                        count += 1;
                    }
                }
            }
            Ok(())
        })?;
        if let Some(mesh) = staged {
            p.mesh = mesh;
        }
        if count > 0 {
            p.snapshot = new_snapshot;
        }
        p.modifiers.extend(ids);
        self.revision.0 += 1;
        self.last = Some(p.summary());
        Ok(PatchResult {
            schema_version: 1,
            scene_id: req.scene_id.clone(),
            base_revision: req.base_revision,
            operation_id: req.operation_id.clone(),
            applied: true,
            new_revision: self.revision,
            changed_parts: if count > 0 {
                vec![p.id.clone()]
            } else {
                vec![]
            },
            recomputed_nodes: vec![],
            recomputed_geometry: count,
            invalidated_checks: vec![],
            diagnostics: vec![],
            resolved_diagnostics: vec![],
            artifacts: vec![],
            extensions: BTreeMap::from([("indexed".into(), json!(p.info()))]),
        })
    }
}
