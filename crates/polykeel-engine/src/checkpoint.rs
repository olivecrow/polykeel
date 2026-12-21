//! Checkpoint payloads travel with the document. No filesystem writes are
//! necessary during a speculative transaction. Coordinates use exact IEEE bits.
use super::*;
use polykeel_mesh::{self as mesh, ProvenanceId, ProvenanceRecord};
#[derive(Serialize, Deserialize)]
struct Corner {
    normal: Option<[u64; 3]>,
    uvs: BTreeMap<String, [u64; 2]>,
    color: Option<[f32; 4]>,
}
#[derive(Serialize, Deserialize)]
struct Face {
    vertices: Vec<u32>,
    corners: Vec<Corner>,
    slot: MaterialSlotId,
    group: Option<FaceGroupId>,
    source: ProvenanceId,
}
#[derive(Serialize, Deserialize)]
struct External {
    part: PartId,
    variant: String,
    indices: Vec<u32>,
    values: Vec<[u64; 2]>,
}
#[derive(Serialize, Deserialize)]
pub struct Recipe {
    node: NodeId,
    modifiers: Vec<ModifierDef>,
    uv: UvAttachments,
    variant: Option<Variant>,
    sources: BTreeMap<NodeId, NodeOp>,
}
#[derive(Serialize, Deserialize)]
struct Payload {
    version: u32,
    id: String,
    profile: CheckpointProfile,
    points: Vec<[u64; 3]>,
    faces: Vec<Face>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    loose_edges: BTreeSet<Edge>,
    crease: Vec<(Edge, f64)>,
    hard: BTreeSet<Edge>,
    seams: BTreeSet<Edge>,
    anchors: BTreeMap<AnchorId, AnchorPose>,
    provenance: Vec<ProvenanceRecord>,
    vertex: BTreeMap<u32, ProvenanceId>,
    external: BTreeMap<String, External>,
    mapping: ContentHash,
    recipe: Option<Recipe>,
}
fn bits(p: DVec3) -> [u64; 3] {
    p.to_array().map(f64::to_bits)
}
fn point(p: [u64; 3]) -> DVec3 {
    DVec3::from_array(p.map(f64::from_bits))
}
fn encode(
    g: &k::Generated,
    id: &str,
    profile: CheckpointProfile,
    recipe: Option<Recipe>,
) -> Result<String> {
    let data = Payload {
        version: 1,
        id: id.into(),
        profile,
        points: g.vertices.iter().copied().map(bits).collect(),
        loose_edges: g.loose_edges.clone(),
        faces: g
            .faces
            .iter()
            .map(|f| Face {
                vertices: f.vertices.clone(),
                slot: f.material_slot.clone(),
                group: f.face_group.clone(),
                source: f.provenance,
                corners: f
                    .corners
                    .iter()
                    .map(|c| Corner {
                        normal: c.normal.map(bits),
                        color: c.color,
                        uvs: c
                            .uvs
                            .iter()
                            .map(|(k, v)| (k.clone(), v.to_array().map(f64::to_bits)))
                            .collect(),
                    })
                    .collect(),
            })
            .collect(),
        anchors: g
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
        crease: g.edge_creases.iter().map(|(&k, &v)| (k, v)).collect(),
        hard: g.hard_edges.clone(),
        seams: g.uv_seams.clone(),
        provenance: g.provenance.records().to_vec(),
        vertex: g.vertex_provenance.clone(),
        mapping: g.corner_mapping_hash(),
        recipe,
        external: g
            .external_uvs
            .iter()
            .map(|(k, u)| {
                (
                    k.clone(),
                    External {
                        part: u.part.clone(),
                        variant: u.variant.clone(),
                        indices: u.corner_indices.clone(),
                        values: u
                            .values
                            .iter()
                            .map(|v| v.to_array().map(f64::to_bits))
                            .collect(),
                    },
                )
            })
            .collect(),
    };
    serde_json::to_string(&data).map_err(invalid)
}
pub fn decode(
    doc: &SceneDocument,
    base: &Path,
    node: &NodeOp,
) -> Result<(k::Generated, Option<Recipe>)> {
    let NodeOp::Checkpoint {
        resource: r,
        checkpoint_id,
        profile,
        geometry_hash,
        topology_hash,
        retain_recipe,
        ..
    } = node
    else {
        return Err(invalid("not a checkpoint"));
    };
    let res = resource(doc, r)?;
    let bytes = if res.uri.starts_with("embedded:") {
        res.extensions
            .get("payload")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing checkpoint payload"))?
            .as_bytes()
            .to_vec()
    } else {
        read(&base.join(&res.uri))?
    };
    checked_hash(&bytes, res)?;
    let data: Payload = serde_json::from_slice(&bytes).map_err(invalid)?;
    if data.version != 1
        || data.id != *checkpoint_id
        || data.profile != *profile
        || retain_recipe.unwrap_or(true) != data.recipe.is_some()
    {
        return Err(invalid("checkpoint manifest mismatch"));
    }
    let mut g = k::Generated::default();
    for r in data.provenance {
        g.provenance.intern(r)?;
    }
    g.vertex_provenance = data.vertex;
    g.mesh.vertices = data.points.into_iter().map(point).collect();
    let uv = |p: [u64; 2]| DVec2::from_array(p.map(f64::from_bits));
    for f in data.faces {
        if g.provenance.get(f.source).is_none() {
            return Err(invalid("invalid checkpoint provenance"));
        }
        g.mesh.faces.push(mesh::PolyFace {
            vertices: f.vertices,
            material_slot: f.slot,
            face_group: f.group,
            provenance: f.source,
            corners: f
                .corners
                .into_iter()
                .map(|c| mesh::CornerAttr {
                    normal: c.normal.map(point),
                    color: c.color,
                    uvs: c.uvs.into_iter().map(|(k, v)| (k, uv(v))).collect(),
                })
                .collect(),
        });
    }
    g.mesh.anchors = data
        .anchors
        .into_iter()
        .map(|(k, a)| {
            (
                k,
                mesh::AnchorPose {
                    position: a.position,
                    axis: a.axis,
                    frame: a.frame,
                },
            )
        })
        .collect();
    g.mesh.edge_creases = data.crease.into_iter().collect();
    g.mesh.loose_edges = data.loose_edges;
    g.mesh.hard_edges = data.hard;
    g.mesh.uv_seams = data.seams;
    let topology = g.topology_hash();
    let mapping = g.corner_mapping_hash();
    for (k, u) in data.external {
        g.mesh.external_uvs.insert(
            k,
            mesh::ExternalUvStream {
                part: u.part,
                variant: u.variant,
                values: u.values.into_iter().map(uv).collect(),
                corner_indices: u.indices,
                topology_hash: topology,
                corner_mapping_hash: mapping,
            },
        );
    }
    let t = k::surface_trimesh(&g)?;
    if mapping != data.mapping
        || t.topology_hash() != *topology_hash
        || t.geometry_hash()? != *geometry_hash
    {
        return Err(invalid("checkpoint geometry or mapping mismatch"));
    }
    Ok((g, data.recipe))
}
fn source(p: &PartDef) -> NodeId {
    p.variants
        .get(&p.variant.unwrap_or(Variant::Default))
        .and_then(|v| v.geometry.clone())
        .unwrap_or_else(|| p.geometry.clone())
}
fn set_source(p: &mut PartDef, node: NodeId) {
    if let Some(v) = p.variants.get_mut(&p.variant.unwrap_or(Variant::Default)) {
        v.geometry = Some(node)
    } else {
        p.geometry = node
    }
}
pub struct Freeze<'a> {
    pub part: &'a PartId,
    pub through: &'a ModifierId,
    pub id: &'a str,
    pub retain: bool,
    pub profile: CheckpointProfile,
}
impl Freeze<'_> {
    pub fn apply(
        &self,
        doc: &mut SceneDocument,
        inputs: &eval::Inputs,
        cache: &mut cache::Cache,
    ) -> Result<()> {
        let id = self.id;
        let node = NodeId::new(format!("checkpoint.{id}"))?;
        if doc.nodes.contains_key(&node)
            || doc.resources.contains_key(id)
            || doc
                .nodes
                .values()
                .any(|n| matches!(n,NodeOp::Checkpoint{checkpoint_id,..} if checkpoint_id==id))
        {
            return Err(invalid("checkpoint already exists"));
        }
        let mut prefix = doc.clone();
        let p = patch::part(&mut prefix, self.part)?;
        let original = source(p);
        let stack = patch::stack(p);
        let split = patch::position(stack, self.through)? + 1;
        let suffix = stack.split_off(split);
        let modifiers = stack.clone();
        let variant = p.variant;
        let uv = patch::attachments(p, variant).clone();
        let mut sources = BTreeMap::new();
        let mut todo = vec![original.clone()];
        while let Some(n) = todo.pop() {
            if sources.contains_key(&n) {
                continue;
            }
            let op = &doc.nodes[&n];
            todo.extend(nodes::dependencies(op).into_iter().cloned());
            sources.insert(n, op.clone());
        }
        let recipe = self.retain.then_some(Recipe {
            node: original,
            modifiers,
            variant,
            uv,
            sources,
        });
        let mut args = inputs.clone();
        args.profile = Some(self.profile);
        let (world, _) = args.build(&prefix, cache)?;
        let out = world.part(self.part.as_str())?;
        let payload = encode(&out.evaluated, id, self.profile, recipe)?;
        let hash = ContentHash::from_bytes(payload.as_bytes());
        let op = NodeOp::Checkpoint {
            checkpoint_id: id.into(),
            resource: id.into(),
            geometry_hash: out.geometry_hash,
            topology_hash: out.topology_hash,
            profile: self.profile,
            retain_recipe: Some(self.retain),
            recipe_ref: self.retain.then(|| id.into()),
            extensions: Extensions::new(),
        };
        doc.resources.insert(
            id.into(),
            ResourceDef {
                uri: format!("embedded:{id}"),
                kind: ResourceKind::Checkpoint,
                hash: Some(hash),
                extensions: BTreeMap::from([("payload".into(), Value::String(payload))]),
            },
        );
        decode(doc, &inputs.base, &op)?;
        doc.nodes.insert(node.clone(), op);
        let p = patch::part(doc, self.part)?;
        set_source(p, node);
        *patch::stack(p) = suffix;
        patch::attachments(p, variant).clear();
        Ok(())
    }
}
pub fn thaw(doc: &mut SceneDocument, base: &Path, id: &PartId, checkpoint: &str) -> Result<()> {
    let node = source(patch::part(doc, id)?);
    let op = doc
        .nodes
        .get(&node)
        .ok_or_else(|| invalid("missing checkpoint"))?;
    let NodeOp::Checkpoint {
        checkpoint_id,
        resource,
        ..
    } = op
    else {
        return Err(invalid("no active checkpoint"));
    };
    if checkpoint_id != checkpoint {
        return Err(invalid("wrong active checkpoint"));
    }
    let res = resource.clone();
    let (_, recipe) = decode(doc, base, op)?;
    let mut recipe = recipe.ok_or_else(|| invalid("checkpoint has no recipe"))?;
    if recipe
        .sources
        .iter()
        .any(|(k, v)| doc.nodes.get(k) != Some(v))
    {
        // Restore the pinned subgraph under fresh IDs, leaving shared inputs alone.
        let mut remap = BTreeMap::new();
        for id in recipe.sources.keys() {
            let new = NodeId::new(format!("thawed.{checkpoint}.{id}"))?;
            if doc.nodes.contains_key(&new) {
                return Err(invalid("recipe node collision"));
            }
            remap.insert(id.clone(), new);
        }
        for (id, mut op) in recipe.sources {
            remap_inputs(&mut op, &remap);
            doc.nodes.insert(remap[&id].clone(), op);
        }
        recipe.node = remap[&recipe.node].clone();
    }
    let p = patch::part(doc, id)?;
    if p.variant != recipe.variant {
        return Err(invalid("wrong checkpoint variant"));
    }
    set_source(p, recipe.node);
    let stack = patch::stack(p);
    recipe.modifiers.append(stack);
    *stack = recipe.modifiers;
    patch::attachments(p, recipe.variant).extend(recipe.uv);
    if !doc.parts.values().any(|p| {
        p.geometry == node
            || p.variants
                .values()
                .any(|v| v.geometry.as_ref() == Some(&node))
    }) && !doc
        .nodes
        .values()
        .any(|op| nodes::dependencies(op).contains(&&node))
    {
        doc.nodes.remove(&node);
        doc.resources.remove(&res);
    }
    Ok(())
}
fn remap_inputs(op: &mut NodeOp, map: &BTreeMap<NodeId, NodeId>) {
    use NodeOp::*;
    let change = |id: &mut NodeId| *id = map[id].clone();
    match op {
        Extrude { profile, .. }
        | Sweep { profile, .. }
        | CurveShell { profile, .. }
        | Molding { profile, .. } => change(profile),
        ProfileBoolean { inputs, .. } | Union { inputs, .. } | Intersect { inputs, .. } => {
            inputs.iter_mut().for_each(change)
        }
        Subtract { base, cutters, .. } => {
            change(base);
            cutters.iter_mut().for_each(change);
        }
        Loft { sections, .. } => sections
            .iter_mut()
            .filter_map(|s| s.profile.as_mut())
            .for_each(change),
        Transform { input, .. }
        | FieldTransform { input, .. }
        | FieldDisplace { input, .. }
        | Solidify { input, .. }
        | LinearArray { input, .. }
        | GridArray { input, .. }
        | RadialArray { input, .. }
        | Mirror { input, .. }
        | ProxyCollider { input, .. } => change(input),
        FieldBoolean { inputs, .. } => inputs.iter_mut().for_each(change),
        FieldSurface { field, .. } => change(field),
        ProjectionCage { low, .. } => change(low),
        _ => {}
    }
}
