use super::*;
use polykeel_field::SdfNode;

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct ProjectionCounts {
    pub projected: usize,
    pub kept_on_miss: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EditEffect {
    TransferSurface {
        corners: usize,
        faces: usize,
        max_hit_distance: f64,
    },
    Cleanup {
        welded_vertices: usize,
        dissolved_edges: usize,
        removed_faces: usize,
        removed_unused: usize,
    },
    LoopCut {
        closed: bool,
        split_faces: usize,
        added_vertices: usize,
    },
}

#[derive(Clone, Debug, Serialize)]
pub struct EditReport {
    pub part: PartId,
    pub modifier: ModifierId,
    #[serde(flatten)]
    pub effect: EditEffect,
}

#[derive(Clone, Copy)]
pub(crate) enum StageReport {
    Projection(ProjectionCounts),
    Edit(EditEffect),
}

#[derive(Clone)]
pub(crate) struct CachedStage {
    pub mesh: Arc<k::Generated>,
    pub report: Option<StageReport>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct EvalSummary {
    /// Counts cover the evaluated stacks, including cached prefixes, once per source part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projection: Option<ProjectionCounts>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<EditReport>,
    pub recomputed_nodes: Vec<NodeId>,
    pub cached_nodes: Vec<NodeId>,
    pub recomputed_parts: Vec<PartId>,
    pub cached_parts: Vec<PartId>,
    pub cached_references: Vec<String>,
    pub recomputed_references: Vec<String>,
    pub recomputed_geometry: u64,
    /// Applied widths per connected edge chain on recomputed modifiers.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub applied_bevel_widths: BTreeMap<String, Vec<f64>>,
    pub total_triangles: usize,
    pub total_vertices: usize,
    pub elapsed_ms: f64,
}

#[derive(Clone, Debug)]
pub struct EvaluatedPart {
    pub node: NodeId,
    pub control: Arc<k::Generated>,
    pub evaluated: Arc<k::Generated>,
    pub(crate) selection_mesh: Arc<polykeel_mesh::EditableMesh<'static>>,
    pub control_surface: Arc<TriMesh>,
    pub mesh: Arc<TriMesh>,
    pub geometry_hash: ContentHash,
    pub topology_hash: ContentHash,
    pub control_hash: ContentHash,
    pub snapshot_hash: ContentHash,
    pub material: MaterialDef,
    pub materials: BTreeMap<MaterialSlotId, MaterialDef>,
    pub variant: Variant,
    pub tier: DetailTier,
    pub instance: Option<InstanceId>,
    pub uv_status: UvBindingStatus,
    pub(crate) placed: PlacedPart,
}
#[derive(Clone, Debug, Default)]
pub struct WorldAssembly {
    pub scene: spatial::SceneAssembly,
    pub parts: BTreeMap<String, EvaluatedPart>,
    pub bounds: Option<Aabb3>,
    pub attachments: BTreeSet<(AssemblyKey, AssemblyKey)>,
    pub preview_only: bool,
}
impl WorldAssembly {
    pub fn placed(&self, part: &EvaluatedPart) -> &PlacedPart {
        &self.scene.parts[&part.placed.key]
    }
    pub fn part(&self, id: &str) -> Result<&EvaluatedPart> {
        self.parts
            .get(id)
            .ok_or_else(|| invalid(format!("unknown part {id}")))
    }
}

#[derive(Clone)]
pub(crate) enum Output {
    Mesh(Arc<k::Generated>),
    Profiles(Vec<Profile2D>),
    Field(SdfNode),
}
#[derive(Clone)]
pub(crate) struct CachedNode {
    pub hash: ContentHash,
    pub output: Arc<Output>,
    pub imported_materials: BTreeMap<MaterialSlotId, MaterialDef>,
}

#[derive(Clone, Default)]
pub(crate) struct Cache {
    pub nodes: BTreeMap<NodeId, CachedNode>,
    pub parts: BTreeMap<PartId, (ContentHash, EvaluatedPart)>,
    pub stages: BTreeMap<ContentHash, CachedStage>,
    pub refs: BTreeMap<ContentHash, (Arc<SceneDocument>, Arc<Cache>)>,
    pub ref_origins: BTreeMap<ContentHash, ContentHash>,
}
impl Cache {
    pub fn output(&self, id: &NodeId) -> Result<&Output> {
        self.nodes
            .get(id)
            .map(|n| n.output.as_ref())
            .ok_or_else(|| invalid(format!("missing node {id}")))
    }
    pub fn mesh(&self, id: &NodeId) -> Result<&Arc<k::Generated>> {
        if let Output::Mesh(m) = self.output(id)? {
            Ok(m)
        } else {
            Err(invalid(format!("{id} must produce a mesh")))
        }
    }
    pub fn profiles(&self, id: &NodeId) -> Result<&[Profile2D]> {
        if let Output::Profiles(p) = self.output(id)? {
            Ok(p)
        } else {
            Err(invalid(format!("{id} must produce a profile")))
        }
    }
    pub fn profile(&self, id: &NodeId) -> Result<&Profile2D> {
        match self.profiles(id)? {
            [p] => Ok(p),
            _ => Err(invalid("expected one connected profile")),
        }
    }
    pub fn field(&self, id: &NodeId) -> Result<&SdfNode> {
        if let Output::Field(f) = self.output(id)? {
            Ok(f)
        } else {
            Err(invalid(format!("{id} must produce a field")))
        }
    }
}
